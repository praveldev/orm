//! One database with its pool.

use std::{fmt, marker::PhantomData, time::Duration};

use pravel::{BoxFuture, OnApplicationShutdown, Result, ShutdownSignal};
use sea_orm::{
    DatabaseConnection, DatabaseConnectionType, DbErr, FromQueryResult, RuntimeErr,
    TransactionOptions, TransactionTrait, TryGetableMany, Value,
};
use sqlx::SqlSafeStr;

use crate::{EntityTarget, OrmOptions, Repository, Transaction, connect, sql};

/// How long the shutdown waits for connections that are still in use.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// One database with its pool (`DataSource`). `Debug` writes the name of `O` only.
pub struct Database<O> {
    connection: DatabaseConnection,
    /// Whether the pool is closed at shutdown: it is not when it was given to [`Database::from_connection`].
    owned: bool,
    marker: PhantomData<fn() -> O>,
}

impl<O: 'static> Database<O> {
    /// Connects, with retries, runs the migrations of `options` and then their `synchronize`
    /// (`DataSource.initialize`). `OrmModule` calls it. Fails with [`OrmError`](crate::OrmError), or with the error of
    /// one of the two; the pool is closed then.
    pub async fn connect(options: &OrmOptions) -> Result<Self> {
        let connection = connect::connect(options, &marker_name::<O>()).await?;
        if let Err(error) = prepare(&connection, options).await {
            // The pool is useless now; a failure to close it adds nothing to the error that stops the start.
            let _ = connection.close_by_ref().await;
            return Err(error);
        }
        Ok(Self {
            connection,
            owned: true,
            marker: PhantomData,
        })
    }

    /// Uses an existing connection, also a `MockDatabase` of SeaORM, for tests. Whoever made it closes it.
    pub fn from_connection(connection: DatabaseConnection) -> Self {
        Self {
            connection,
            owned: false,
            marker: PhantomData,
        }
    }

    /// Returns the connection, for every query of SeaORM: `User::find_all().all(db.connection())`
    /// (`dataSource.manager`). Their values are not checked: on SQLite and PostgreSQL, a `u64` above `i64::MAX` makes
    /// them panic.
    pub fn connection(&self) -> &DatabaseConnection {
        &self.connection
    }

    /// Returns a repository that was not injected (`getRepository`).
    pub fn repository<Target: EntityTarget>(&self) -> Repository<Target, O> {
        Repository::new(self.connection.clone())
    }

    /// Runs `work` in a transaction (`transaction`), in which every repository needs
    /// [`Repository::with_transaction`].
    ///
    /// One that was not given it uses another connection of the pool: it does not see the changes and is not rolled
    /// back. With one connection, as in SQLite, it waits for the `acquire_timeout` and fails. The compiler cannot see
    /// this.
    ///
    /// It commits when `work` returns `Ok`. It rolls back when `work` returns an error, which is returned, or when the
    /// future is dropped. Fails when beginning or committing fails.
    ///
    /// ```no_run
    /// # use pravel_orm::{Database, Repository, prelude::*};
    /// # mod user { use pravel_orm::prelude::*;
    /// #   #[derive(Clone, Debug, PartialEq, DeriveEntityModel)] #[sea_orm(table_name = "users")]
    /// #   pub struct Model { #[sea_orm(primary_key)] pub id: i64, pub name: String }
    /// #   #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)] pub enum Relation {}
    /// #   impl ActiveModelBehavior for ActiveModel {} }
    /// # struct Main;
    /// # async fn run(db: Database<Main>, users: Repository<user::Entity, Main>) -> pravel::Result<()> {
    /// let created = db
    ///     .transaction(async |tx| {
    ///         users
    ///             .with_transaction(tx)
    ///             .insert(user::ActiveModel { name: Set("Ada".into()), ..Default::default() })
    ///             .await
    ///     })
    ///     .await?;
    /// # let _ = created; Ok(()) }
    /// ```
    pub async fn transaction<T, F>(&self, work: F) -> Result<T>
    where
        F: for<'t> AsyncFnOnce(&'t Transaction<O>) -> Result<T>,
    {
        let transaction = self.begin().await?;
        match work(&transaction).await {
            Ok(value) => {
                transaction.commit().await?;
                Ok(value)
            }
            Err(error) => {
                if let Err(failure) = transaction.rollback().await {
                    tracing::warn!("the rollback failed after an error: {failure}");
                }
                Err(error)
            }
        }
    }

    /// Begins a transaction (`createQueryRunner` and `startTransaction`). Dropping it without `commit` rolls back.
    /// Fails without a connection.
    pub async fn begin(&self) -> Result<Transaction<O>> {
        Ok(Transaction::new(self.connection.begin().await?))
    }

    /// Same, with an isolation level, an access mode or a mode of SQLite.
    pub async fn begin_with(&self, options: TransactionOptions) -> Result<Transaction<O>> {
        Ok(Transaction::new(
            self.connection.begin_with_options(options).await?,
        ))
    }

    /// Asks the database for a sign of life. The future does not borrow, so a health check can take it as it is.
    pub fn ping(&self) -> BoxFuture<'static, Result<()>> {
        let connection = self.connection.clone();
        Box::pin(async move { Ok(connection.ping().await?) })
    }

    /// Runs plain SQL and returns every row as a `T`, filled by the names of the columns (`dataSource.query`). `T` derives
    /// `FromQueryResult`, or is the model of an entity. Give a computed column a name with `AS`.
    ///
    /// Values go into `parameters`, never into the text: `[id.into(), "Ada".into()]`, or `[]` without any. The text has the
    /// placeholders of the database, `?` for SQLite and MySQL and `$1` for PostgreSQL; nothing translates them. A text made
    /// at run time needs [`AssertSqlSafe`](sqlx::AssertSqlSafe): use it only when no input of a user is in the text.
    ///
    /// Fails when the database does, or when a column is missing, is `NULL` or has another type than its field. A missing
    /// column gives `None` to a field that is an `Option`. Fails before anything is sent when the database cannot take a
    /// parameter: a `u64` above `i64::MAX` on SQLite and PostgreSQL, an array on SQLite and MySQL, and on PostgreSQL an
    /// array of `u8` or with a `NULL` or an element of another type.
    pub async fn query<T: FromQueryResult>(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<Vec<T>> {
        sql::query(self.connected()?, sql, parameters).await
    }

    /// Like [`query`](Self::query), for the first row, or `None` without one (`dataSource.query`). Further rows are not an
    /// error; add `LIMIT 1` and `ORDER BY` when there can be some. Fails as `query` does.
    pub async fn query_one<T: FromQueryResult>(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<Option<T>> {
        sql::query_one(self.connected()?, sql, parameters).await
    }

    /// Like [`query`](Self::query), with the columns by position (`dataSource.query`): `(String, i64)`, or `i64` for a
    /// single column. Up to 12 columns; those after the last one of `T` are ignored. Fails as `query` does, and when the
    /// row has fewer columns than `T`.
    pub async fn query_tuples<T: TryGetableMany>(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<Vec<T>> {
        sql::query_tuples(self.connected()?, sql, parameters).await
    }

    /// Like [`query_tuples`](Self::query_tuples), for the first row, or `None` without one (`dataSource.query`).
    /// Fails as `query_tuples` does.
    pub async fn query_one_tuple<T: TryGetableMany>(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<Option<T>> {
        sql::query_one_tuple(self.connected()?, sql, parameters).await
    }

    /// Runs one statement that returns no rows, and returns how many rows it inserted, updated or deleted
    /// (`dataSource.query`). The number says nothing for other statements, such as `CREATE TABLE`. Text and parameters are
    /// those of [`query`](Self::query). Fails when the database does.
    pub async fn execute(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<u64> {
        sql::execute(self.connected()?, sql, parameters).await
    }

    /// Returns the connection, or `DbErr::Conn` when it is `Disconnected`, on which SeaORM panics when asked for the
    /// kind of its database.
    fn connected(&self) -> Result<&DatabaseConnection> {
        match self.connection.inner {
            DatabaseConnectionType::Disconnected => {
                Err(DbErr::Conn(RuntimeErr::Internal("Disconnected".to_owned())).into())
            }
            _ => Ok(&self.connection),
        }
    }

    /// Runs the migrations of `M` that this database has not had yet (`dataSource.runMigrations`, `migration:run`), as
    /// [`OrmOptions::migrations`] does at the start. Fails with the error of the first migration that fails, or when the
    /// database had one that `M` does not know.
    #[cfg(feature = "migrations")]
    pub async fn run_migrations<M: crate::migrations::MigratorTrait>(&self) -> Result<()> {
        use crate::migrations::{Direction, migrate};
        migrate::<M>(self.connected()?, Direction::Up).await
    }

    /// Reverts the newest migration that this database had, with its `down` (`dataSource.undoLastMigration`,
    /// `migration:revert`). Does nothing when there is none. Fails when the migration has no `down`, and, before it
    /// changes anything, when a migration that is earlier in the list ran later than the one it would revert.
    #[cfg(feature = "migrations")]
    pub async fn undo_last_migration<M: crate::migrations::MigratorTrait>(&self) -> Result<()> {
        use crate::migrations::{Direction, migrate};
        migrate::<M>(self.connected()?, Direction::Down).await
    }

    /// Returns the sqlx pool, for plain SQL. Fails with [`OrmError::WrongDatabase`](crate::OrmError::WrongDatabase) when this is another kind of
    /// database.
    #[cfg(feature = "postgres")]
    pub fn postgres_pool(&self) -> Result<&sqlx::PgPool, crate::OrmError> {
        match self.connection.inner {
            DatabaseConnectionType::SqlxPostgresPoolConnection(_) => {
                Ok(self.connection.get_postgres_connection_pool())
            }
            _ => Err(crate::OrmError::WrongDatabase("PostgreSQL")),
        }
    }

    /// Returns the sqlx pool, for plain SQL. Fails with [`OrmError::WrongDatabase`](crate::OrmError::WrongDatabase) when this is another kind of
    /// database.
    #[cfg(feature = "mysql")]
    pub fn mysql_pool(&self) -> Result<&sqlx::MySqlPool, crate::OrmError> {
        match self.connection.inner {
            DatabaseConnectionType::SqlxMySqlPoolConnection(_) => {
                Ok(self.connection.get_mysql_connection_pool())
            }
            _ => Err(crate::OrmError::WrongDatabase("MySQL")),
        }
    }

    /// Returns the sqlx pool, for plain SQL. Fails with [`OrmError::WrongDatabase`](crate::OrmError::WrongDatabase) when this is another kind of
    /// database.
    #[cfg(feature = "sqlite")]
    pub fn sqlite_pool(&self) -> Result<&sqlx::SqlitePool, crate::OrmError> {
        match self.connection.inner {
            DatabaseConnectionType::SqlxSqlitePoolConnection(_) => {
                Ok(self.connection.get_sqlite_connection_pool())
            }
            _ => Err(crate::OrmError::WrongDatabase("SQLite")),
        }
    }
}

impl<O: 'static> OnApplicationShutdown for Database<O> {
    /// Closes the pool (`DataSource.destroy`), after waiting 5 seconds at most for the connections in use; it then
    /// logs a warning and goes on. A database made with [`Database::from_connection`] is left open.
    async fn on_application_shutdown(&self, _signal: Option<ShutdownSignal>) -> Result<()> {
        if !self.owned {
            return Ok(());
        }
        let name = marker_name::<O>();
        match tokio::time::timeout(CLOSE_TIMEOUT, self.connection.close_by_ref()).await {
            Ok(closed) => Ok(closed?),
            Err(_) => {
                tracing::warn!(
                    "the database `{name}` still has connections in use after {CLOSE_TIMEOUT:?}: it is left open"
                );
                Ok(())
            }
        }
    }
}

impl<O> fmt::Debug for Database<O> {
    /// Writes the name of `O`. The connection is left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Database<{}>", marker_name::<O>())
    }
}

/// Changes the tables as `options` ask, before the database is used: its migrations first, then `synchronize`. Fails
/// with the error of the first that does.
async fn prepare(connection: &DatabaseConnection, options: &OrmOptions) -> Result<()> {
    if let Some(migrate) = &options.migrations {
        migrate(connection.clone()).await?;
    }
    #[cfg(feature = "synchronize")]
    if let Some(register) = options.entities.as_ref().filter(|_| options.synchronize) {
        crate::synchronize::synchronize(connection, register, true)
            .await
            .1?;
    }
    Ok(())
}

/// Returns the name of a marker type without its path, as it is written in a log.
pub(crate) fn marker_name<O: ?Sized>() -> String {
    let full = std::any::type_name::<O>();
    let mut name = String::new();
    let mut segment = String::new();
    for character in full.chars() {
        if character.is_alphanumeric() || character == '_' || character == ':' {
            segment.push(character);
        } else {
            name.push_str(segment.rsplit("::").next().unwrap_or_default());
            segment.clear();
            name.push(character);
        }
    }
    name.push_str(segment.rsplit("::").next().unwrap_or_default());
    name
}
