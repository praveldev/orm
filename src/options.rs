//! The options of one database, the counterpart of the options of `TypeOrmModule.forRoot`.

use std::{fmt, future::Future, sync::Arc, time::Duration};

use pravel::{BoxFuture, Result};
use sea_orm::{ConnectOptions, DatabaseConnection};

use crate::connect::kind_of;

/// Default size of the pool, except for SQLite.
pub(crate) const DEFAULT_MAX_CONNECTIONS: u32 = 10;

/// Default time a query waits for a free connection, and one attempt to connect may take.
const DEFAULT_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

/// Default number of attempts to connect at the start (`retryAttempts`).
const DEFAULT_RETRY_ATTEMPTS: u32 = 10;

/// Default wait between two attempts to connect (`retryDelay`).
const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(3);

/// A change of the settings of SeaORM and sqlx.
pub(crate) type Configure = Arc<dyn Fn(&mut ConnectOptions) + Send + Sync>;

/// The work of `migrations_run`.
pub(crate) type Migrations =
    Arc<dyn Fn(DatabaseConnection) -> BoxFuture<'static, Result<()>> + Send + Sync>;

/// The entities of `entities` and `synchronize`.
#[cfg(any(feature = "migrations", feature = "synchronize"))]
pub(crate) type Register = Arc<dyn Fn(crate::Entities) -> crate::Entities + Send + Sync>;

/// How to connect to one database (the options of `TypeOrmModule.forRoot`). `Debug` writes the kind of database and
/// the limits, never the URL.
#[derive(Clone)]
pub struct OrmOptions {
    /// The URL, with its password. Never printed.
    pub(crate) url: String,
    pub(crate) max_connections: Option<u32>,
    pub(crate) acquire_timeout: Duration,
    pub(crate) retry_attempts: u32,
    pub(crate) retry_delay: Duration,
    pub(crate) logging: bool,
    pub(crate) configure: Option<Configure>,
    pub(crate) migrations: Option<Migrations>,
    #[cfg(feature = "migrations")]
    pub(crate) migrator: Option<Arc<dyn crate::migrations::AnyMigrator>>,
    #[cfg(any(feature = "migrations", feature = "synchronize"))]
    pub(crate) entities: Option<Register>,
    /// Whether the start of the application creates what the tables lack.
    #[cfg(feature = "synchronize")]
    pub(crate) synchronize: bool,
}

impl OrmOptions {
    /// Connects to `url`: `postgres://..`, `postgresql://..`, `mysql://..` or `sqlite:..`, each with its cargo
    /// feature (`type` and `url` of `TypeOrmModule.forRoot`).
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            max_connections: None,
            acquire_timeout: DEFAULT_ACQUIRE_TIMEOUT,
            retry_attempts: DEFAULT_RETRY_ATTEMPTS,
            retry_delay: DEFAULT_RETRY_DELAY,
            logging: false,
            configure: None,
            migrations: None,
            #[cfg(feature = "migrations")]
            migrator: None,
            #[cfg(any(feature = "migrations", feature = "synchronize"))]
            entities: None,
            #[cfg(feature = "synchronize")]
            synchronize: false,
        }
    }

    /// Sets the size of the pool (`poolSize`). Default: 10, and 1 for SQLite.
    pub fn max_connections(mut self, connections: u32) -> Self {
        self.max_connections = Some(connections);
        self
    }

    /// Sets how long a query waits for a free connection, and one attempt to connect may take
    /// (`connectTimeoutMS`). Default: 5 seconds.
    pub fn acquire_timeout(mut self, timeout: Duration) -> Self {
        self.acquire_timeout = timeout;
        self
    }

    /// Sets how often to try to connect at the start, the first time included (`retryAttempts`). Default: 10; 0
    /// counts as 1.
    pub fn retry_attempts(mut self, attempts: u32) -> Self {
        self.retry_attempts = attempts;
        self
    }

    /// Sets the wait between two attempts (`retryDelay`). Default: 3 seconds.
    pub fn retry_delay(mut self, delay: Duration) -> Self {
        self.retry_delay = delay;
        self
    }

    /// Logs each statement, without its values, at info (`logging`). Default: `false`.
    pub fn logging(mut self, logging: bool) -> Self {
        self.logging = logging;
        self
    }

    /// Changes any other setting of SeaORM or sqlx (`extra`). Runs last, so it wins over the methods above.
    ///
    /// A connection that was idle for a second or more is pinged before it is used; a hotter one is not, and if the
    /// server closed it, its next query fails. `test_before_acquire(true)` pings every time,
    /// `test_before_acquire(false)` never, and `test_before_acquire_if_idle_for(..)` sets another threshold.
    ///
    /// `change` is called for each attempt to connect, and once more before the first one, on options that are
    /// thrown away, to see whether it asks for the ping.
    ///
    /// Do not print the `ConnectOptions` it receives: its `Debug` has the URL.
    pub fn connect_options(
        mut self,
        change: impl Fn(&mut ConnectOptions) + Send + Sync + 'static,
    ) -> Self {
        self.configure = Some(Arc::new(change));
        self
    }

    /// Runs migrations at the start, after connecting and before anything else can use the database
    /// (`migrationsRun`). Without this call, `migrations` or `synchronize`, nothing changes the tables. An error stops
    /// the start.
    ///
    /// It runs once, and is not repeated after an error. Nodes that start together all run it: `sqlx::migrate!` takes
    /// a lock. For migrations of `sea-orm-migration`, use `migrations::<Migrator>()` of the cargo feature
    /// `migrations`, which takes one on PostgreSQL.
    pub fn migrations_run<F, Fut>(mut self, run: F) -> Self
    where
        F: Fn(DatabaseConnection) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        self.migrations = Some(Arc::new(move |connection| Box::pin(run(connection))));
        self
    }

    /// Names the migrations of this database without running them at the start (`migrations` with
    /// `migrationsRun: false`). `pravel migration:run` runs them, and so does
    /// [`Database::run_migrations`](crate::Database::run_migrations). The last call of this and
    /// [`migrations`](Self::migrations) names them.
    #[cfg(feature = "migrations")]
    pub fn migrator<M: crate::migrations::MigratorTrait + 'static>(mut self) -> Self {
        self.migrator = Some(crate::migrations::any_migrator::<M>());
        self
    }

    /// Runs the migrations of `M` that this database has not had yet, at the start, after connecting and before
    /// anything else can use it (`migrations` with `migrationsRun: true`). An error stops the start. It takes the place
    /// of [`migrations_run`](Self::migrations_run): the last call of the two wins. It names them for
    /// `pravel migration:run` too, as [`migrator`](Self::migrator) does.
    ///
    /// **Several nodes that start together.** On PostgreSQL the first one migrates and the others wait for it. On MySQL
    /// nothing keeps them apart: call [`Database::run_migrations`](crate::Database::run_migrations) from the
    /// deployment, before the nodes start.
    ///
    /// On PostgreSQL all of it is one transaction. A statement that cannot run in one, such as
    /// `CREATE INDEX CONCURRENTLY`, needs `migrations_run(|db| async move { Ok(Migrator::up(&db, None).await?) })`,
    /// which waits for nobody.
    #[cfg(feature = "migrations")]
    pub fn migrations<M: crate::migrations::MigratorTrait + 'static>(self) -> Self {
        use crate::migrations::{Direction, migrate};
        self.migrator::<M>()
            .migrations_run(|db| async move { migrate::<M>(&db, Direction::Up).await })
    }

    /// Lists the entities of this database and changes nothing (`entities`). `pravel migration:generate` compares them
    /// with the tables. List every entity: a table without one is only named, never dropped.
    /// `.entities(|list| list.register(User).register(Order))`. The last call of this and `synchronize` is the list.
    #[cfg(any(feature = "migrations", feature = "synchronize"))]
    pub fn entities(
        mut self,
        register: impl Fn(crate::Entities) -> crate::Entities + Send + Sync + 'static,
    ) -> Self {
        self.entities = Some(Arc::new(register));
        self
    }

    /// Creates what the tables of the listed entities lack at the start: tables, columns, unique keys, indexes and
    /// foreign keys (`synchronize`). **For development and tests only.** It runs after
    /// [`migrations_run`](Self::migrations_run), and an error stops the start.
    ///
    /// It never drops a table or a column, and never changes the type of one: another type is a warning in the log.
    /// `#[sea_orm(renamed_from = "old_name")]` renames a column.
    ///
    /// It does drop a unique index that the entity does not declare, such as that of a removed `unique_key`, also one
    /// that you or a migration added. On SQLite, the key that `unique` made together with the table stays when
    /// `unique` is removed. It does not see the `WHERE` of a partial index, such as `WHERE deleted_at IS NULL`, nor on
    /// SQLite the expression of an index: such a unique index is dropped. Each drop is a warning in the log.
    ///
    /// A new column of a table with rows must be an `Option` or have a `default_value`. A new column may be `unique`.
    /// When two rows would share its default, the start fails: on SQLite the column is added and the start fails until
    /// the rows differ; PostgreSQL and MySQL do not add the column, so write an `Option` there. On SQLite it adds no
    /// foreign key to a table that exists. Nodes that start together are not kept apart.
    ///
    /// List every entity that a listed one refers to:
    /// `.synchronize(|schema| schema.register(User).register(Order))`.
    #[cfg(feature = "synchronize")]
    pub fn synchronize(
        mut self,
        register: impl Fn(crate::Entities) -> crate::Entities + Send + Sync + 'static,
    ) -> Self {
        self.synchronize = true;
        self.entities(register)
    }
}

impl fmt::Debug for OrmOptions {
    /// Writes the kind of database and the limits. The URL, the user and the password are left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("OrmOptions");
        debug
            .field("database", &kind_of(&self.url).map(|kind| kind.name()))
            .field("max_connections", &self.max_connections)
            .field("acquire_timeout", &self.acquire_timeout)
            .field("retry_attempts", &self.retry_attempts)
            .field("retry_delay", &self.retry_delay)
            .field("logging", &self.logging)
            .field("migrations_run", &self.migrations.is_some());
        #[cfg(feature = "synchronize")]
        debug.field("synchronize", &self.synchronize);
        debug.finish_non_exhaustive()
    }
}
