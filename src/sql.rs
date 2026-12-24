//! Plain SQL, once for [`Database`](crate::Database) and [`Transaction`](crate::Transaction).

use pravel::Result;
#[cfg(feature = "postgres")]
use sea_orm::sea_query::{ArrayType, OptionEnum};
use sea_orm::{
    ConnectionTrait, DbBackend, DbErr, ExecResult, FromQueryResult, QueryResult, Statement,
    TryGetableMany, Value, entity::prelude::async_trait,
};
use sqlx::SqlSafeStr;

/// Makes the statement of `sql` for the kind of database behind `connection`, with `parameters` bound to it. Fails
/// when the database cannot take one of them, before anything is sent.
fn statement(
    connection: &impl ConnectionTrait,
    sql: impl SqlSafeStr,
    parameters: impl IntoIterator<Item = Value>,
) -> Result<Statement, DbErr> {
    let backend = connection.get_database_backend();
    let values: Vec<Value> = parameters.into_iter().collect();
    values.iter().try_for_each(|value| check(backend, value))?;
    let sql = sql.into_sql_str();
    Ok(Statement::from_sql_and_values(
        backend,
        sql.as_str(),
        values,
    ))
}

/// A connection that runs `check` on the values of every statement before it passes it on. What SeaORM builds for a
/// [`Repository`](crate::Repository), its hooks of `ActiveModelBehavior` included, goes through this.
pub(crate) struct Checked<'c, C>(pub(crate) &'c C);

impl<C: ConnectionTrait> Checked<'_, C> {
    /// Returns `statement` back. Fails when the database cannot take one of its values.
    fn checked(&self, statement: Statement) -> Result<Statement, DbErr> {
        if let Some(values) = &statement.values {
            values
                .0
                .iter()
                .try_for_each(|value| check(statement.db_backend, value))?;
        }
        Ok(statement)
    }
}

#[async_trait::async_trait]
impl<C: ConnectionTrait> ConnectionTrait for Checked<'_, C> {
    /// Returns that of the connection.
    fn get_database_backend(&self) -> DbBackend {
        self.0.get_database_backend()
    }

    /// Checks the values, then executes. Fails on a value the database cannot take, and when the database does.
    async fn execute_raw(&self, statement: Statement) -> Result<ExecResult, DbErr> {
        self.0.execute_raw(self.checked(statement)?).await
    }

    /// Executes text, which has no values. Fails when the database does.
    async fn execute_unprepared(&self, sql: &str) -> Result<ExecResult, DbErr> {
        self.0.execute_unprepared(sql).await
    }

    /// Checks the values, then reads one row. Fails as `execute_raw` does.
    async fn query_one_raw(&self, statement: Statement) -> Result<Option<QueryResult>, DbErr> {
        self.0.query_one_raw(self.checked(statement)?).await
    }

    /// Checks the values, then reads every row. Fails as `execute_raw` does.
    async fn query_all_raw(&self, statement: Statement) -> Result<Vec<QueryResult>, DbErr> {
        self.0.query_all_raw(self.checked(statement)?).await
    }

    /// Returns that of the connection.
    fn support_returning(&self) -> bool {
        self.0.support_returning()
    }

    /// Returns that of the connection.
    fn is_mock_connection(&self) -> bool {
        self.0.is_mock_connection()
    }
}

/// Refuses a value on which the binding of SeaORM (`sea-query-sqlx`) panics. The error does not quote the value.
fn check(backend: DbBackend, value: &Value) -> Result<(), DbErr> {
    match value {
        // Only MySQL has unsigned integers; the others get an `i64`.
        Value::BigUnsigned(Some(number)) if backend != DbBackend::MySql => i64::try_from(*number)
            .map(drop)
            .map_err(|source| DbErr::TryIntoErr {
                from: "u64",
                into: "i64",
                source: std::sync::Arc::new(source),
            }),
        #[cfg(feature = "postgres")]
        Value::Array(kind, elements) => {
            if backend != DbBackend::Postgres {
                return Err(DbErr::Type(
                    "this database takes no array as a parameter".to_owned(),
                ));
            }
            // The driver panics on every array of `u8`, also an empty one; `Vec<u8>` is bytes and not an array.
            if *kind == ArrayType::TinyUnsigned {
                return Err(DbErr::Type("an array of `u8` cannot be bound".to_owned()));
            }
            for element in elements.iter().flat_map(|elements| elements.iter()) {
                check(backend, element)?;
                if !fits(kind, element) {
                    return Err(DbErr::Type(
                        "an element of an array is `NULL` or has another type".to_owned(),
                    ));
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Says whether `element` is a value, not `NULL`, of an array of `kind`. A kind of a feature that this crate does not
/// forward is not looked at.
#[cfg(feature = "postgres")]
fn fits(kind: &ArrayType, element: &Value) -> bool {
    /// Matches the element against the variant of the kind.
    macro_rules! is {
        ($variant:ident) => {
            matches!(element, Value::$variant(Some(_)))
        };
    }
    match kind {
        ArrayType::Bool => is!(Bool),
        ArrayType::TinyInt => is!(TinyInt),
        ArrayType::SmallInt => is!(SmallInt),
        ArrayType::Int => is!(Int),
        ArrayType::BigInt => is!(BigInt),
        ArrayType::SmallUnsigned => is!(SmallUnsigned),
        ArrayType::Unsigned => is!(Unsigned),
        ArrayType::BigUnsigned => is!(BigUnsigned),
        ArrayType::Float => is!(Float),
        ArrayType::Double => is!(Double),
        ArrayType::String => is!(String),
        ArrayType::Char => is!(Char),
        ArrayType::Bytes => is!(Bytes),
        ArrayType::Enum(_) => matches!(element, Value::Enum(OptionEnum::Some(_))),
        #[cfg(feature = "with-chrono")]
        ArrayType::ChronoDate => is!(ChronoDate),
        #[cfg(feature = "with-chrono")]
        ArrayType::ChronoTime => is!(ChronoTime),
        #[cfg(feature = "with-chrono")]
        ArrayType::ChronoDateTime => is!(ChronoDateTime),
        #[cfg(feature = "with-chrono")]
        ArrayType::ChronoDateTimeUtc => is!(ChronoDateTimeUtc),
        #[cfg(feature = "with-chrono")]
        ArrayType::ChronoDateTimeLocal => is!(ChronoDateTimeLocal),
        #[cfg(feature = "with-chrono")]
        ArrayType::ChronoDateTimeWithTimeZone => is!(ChronoDateTimeWithTimeZone),
        #[cfg(feature = "with-time")]
        ArrayType::TimeDate => is!(TimeDate),
        #[cfg(feature = "with-time")]
        ArrayType::TimeTime => is!(TimeTime),
        #[cfg(feature = "with-time")]
        ArrayType::TimeDateTime => is!(TimeDateTime),
        #[cfg(feature = "with-time")]
        ArrayType::TimeDateTimeWithTimeZone => is!(TimeDateTimeWithTimeZone),
        #[cfg(feature = "with-uuid")]
        ArrayType::Uuid => is!(Uuid),
        #[cfg(feature = "with-rust_decimal")]
        ArrayType::Decimal => is!(Decimal),
        #[cfg(feature = "with-bigdecimal")]
        ArrayType::BigDecimal => is!(BigDecimal),
        #[cfg(feature = "with-json")]
        ArrayType::Json => is!(Json),
        // There is no other kind when every feature that adds one is one of this crate.
        #[allow(unreachable_patterns)]
        _ => true,
    }
}

/// Maps every row with `map`. Fails with the first error of `map`.
fn map_rows<T>(rows: &[QueryResult], map: fn(&QueryResult) -> Result<T, DbErr>) -> Result<Vec<T>> {
    Ok(rows.iter().map(map).collect::<Result<_, _>>()?)
}

/// Fills a `T` by the names of the columns. Fails when a column does not fit its field.
fn by_name<T: FromQueryResult>(row: &QueryResult) -> Result<T, DbErr> {
    T::from_query_result(row, "")
}

/// Reads a `T` from the columns by position. Fails when a column is missing or does not fit.
fn by_position<T: TryGetableMany>(row: &QueryResult) -> Result<T, DbErr> {
    row.try_get_many_by_index()
}

/// Returns every row by name. Fails when the database or a row does.
pub(crate) async fn query<T: FromQueryResult>(
    connection: &impl ConnectionTrait,
    sql: impl SqlSafeStr,
    parameters: impl IntoIterator<Item = Value>,
) -> Result<Vec<T>> {
    let statement = statement(connection, sql, parameters)?;
    map_rows(&connection.query_all_raw(statement).await?, by_name)
}

/// Returns the first row by name, or `None`. Fails when the database or the row does.
pub(crate) async fn query_one<T: FromQueryResult>(
    connection: &impl ConnectionTrait,
    sql: impl SqlSafeStr,
    parameters: impl IntoIterator<Item = Value>,
) -> Result<Option<T>> {
    let statement = statement(connection, sql, parameters)?;
    let row = connection.query_one_raw(statement).await?;
    Ok(row.as_ref().map(by_name).transpose()?)
}

/// Returns every row by position. Fails when the database or a row does.
pub(crate) async fn query_tuples<T: TryGetableMany>(
    connection: &impl ConnectionTrait,
    sql: impl SqlSafeStr,
    parameters: impl IntoIterator<Item = Value>,
) -> Result<Vec<T>> {
    let statement = statement(connection, sql, parameters)?;
    map_rows(&connection.query_all_raw(statement).await?, by_position)
}

/// Returns the first row by position, or `None`. Fails when the database or the row does.
pub(crate) async fn query_one_tuple<T: TryGetableMany>(
    connection: &impl ConnectionTrait,
    sql: impl SqlSafeStr,
    parameters: impl IntoIterator<Item = Value>,
) -> Result<Option<T>> {
    let statement = statement(connection, sql, parameters)?;
    let row = connection.query_one_raw(statement).await?;
    Ok(row.as_ref().map(by_position).transpose()?)
}

/// Runs a statement and returns the number of rows it changed. Fails when the database does.
pub(crate) async fn execute(
    connection: &impl ConnectionTrait,
    sql: impl SqlSafeStr,
    parameters: impl IntoIterator<Item = Value>,
) -> Result<u64> {
    let statement = statement(connection, sql, parameters)?;
    Ok(connection.execute_raw(statement).await?.rows_affected())
}
