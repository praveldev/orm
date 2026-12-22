//! Answers for errors of the database.

use pravel::{
    ArgumentsHost, ContextType, Exception, ExceptionFilter, Injectable, Reply, Result,
    RpcException, StatusCode, Value,
};
use sea_orm::DbErr;

use crate::connect::sqlx_error;

/// What went wrong, as far as an answer is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// A value that must be unique is taken.
    Unique,
    /// A row points at a row that is not there, or is pointed at.
    ForeignKey,
    /// There is no such row.
    NotFound,
    /// The database cannot be reached.
    Unavailable,
    /// Anything else.
    Other,
}

impl Fault {
    /// Returns the status and the message of the answer.
    fn answer(self) -> (StatusCode, &'static str) {
        match self {
            Self::Unique => (StatusCode::CONFLICT, "Already exists"),
            Self::ForeignKey => (StatusCode::CONFLICT, "Conflicts with related data"),
            Self::NotFound => (StatusCode::NOT_FOUND, "Not Found"),
            Self::Unavailable => (StatusCode::SERVICE_UNAVAILABLE, "Service Unavailable"),
            Self::Other => (StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
        }
    }
}

/// Sorts an error of SeaORM.
fn fault_of_db(error: &DbErr) -> Fault {
    match error {
        DbErr::RecordNotFound(_) | DbErr::RecordNotUpdated => Fault::NotFound,
        DbErr::ConnectionAcquire(_) | DbErr::Conn(_) => Fault::Unavailable,
        other => sqlx_error(other).map_or(Fault::Other, fault_of_sqlx),
    }
}

/// Sorts an error of sqlx.
fn fault_of_sqlx(error: &sqlx::Error) -> Fault {
    match error {
        sqlx::Error::RowNotFound => Fault::NotFound,
        sqlx::Error::Io(_) | sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed => {
            Fault::Unavailable
        }
        sqlx::Error::Database(failure) if failure.is_unique_violation() => Fault::Unique,
        sqlx::Error::Database(failure) if failure.is_foreign_key_violation() => Fault::ForeignKey,
        // PostgreSQL: `57P..` while the server stops or starts, `53300` when it has no connection left.
        sqlx::Error::Database(failure)
            if failure
                .code()
                .is_some_and(|code| code.starts_with("57P") || code == "53300") =>
        {
            Fault::Unavailable
        }
        _ => Fault::Other,
    }
}

/// Sorts an exception that carries an error of SeaORM or sqlx. Returns `None` for any other.
fn fault_of(exception: &Exception) -> Option<Fault> {
    if let Some(error) = exception.downcast_ref::<DbErr>() {
        return Some(fault_of_db(error));
    }
    exception.downcast_ref::<sqlx::Error>().map(fault_of_sqlx)
}

/// Escapes control characters, so that a text cannot start a line of the log.
fn one_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_control() {
            line.extend(character.escape_default());
        } else {
            line.push(character);
        }
    }
    line
}

/// Writes an error of sqlx for the log, without what can quote a value or the URL. The message of the server is left
/// out, and so is the cause of a failed encoding, decoding or configuration.
fn line_of_sqlx(error: &sqlx::Error) -> String {
    match error {
        sqlx::Error::Database(failure) => {
            let mut line = format!("error returned from database: kind {:?}", failure.kind());
            let code = failure.code();
            for (name, value) in [
                ("code", code.as_deref()),
                ("table", failure.table()),
                ("constraint", failure.constraint()),
            ] {
                if let Some(value) = value {
                    line = format!("{line}, {name} {}", one_line(value));
                }
            }
            line
        }
        sqlx::Error::Configuration(_) => "error with configuration".to_owned(),
        sqlx::Error::Encode(_) => "error occurred while encoding a value".to_owned(),
        sqlx::Error::Decode(_) => "error occurred while decoding".to_owned(),
        sqlx::Error::ColumnDecode { index, .. } => {
            format!("error occurred while decoding column {}", one_line(index))
        }
        sqlx::Error::InvalidArgument(_)
        | sqlx::Error::Io(_)
        | sqlx::Error::Tls(_)
        | sqlx::Error::Protocol(_)
        | sqlx::Error::RowNotFound
        | sqlx::Error::TypeNotFound { .. }
        | sqlx::Error::ColumnIndexOutOfBounds { .. }
        | sqlx::Error::ColumnNotFound(_)
        | sqlx::Error::PoolTimedOut
        | sqlx::Error::PoolClosed
        | sqlx::Error::WorkerCrashed
        | sqlx::Error::InvalidSavePointStatement
        | sqlx::Error::BeginFailed => one_line(&error.to_string()),
        // A variant that is not known here may quote anything.
        _ => "another error of sqlx".to_owned(),
    }
}

/// Writes an error of SeaORM for the log, on one line and without what can quote a value.
fn line_of_db(error: &DbErr) -> String {
    if let Some(inner) = sqlx_error(error) {
        return line_of_sqlx(inner);
    }
    match error {
        DbErr::Type(_) => "Type Error".to_owned(),
        DbErr::Json(_) => "Json Error".to_owned(),
        DbErr::TryIntoErr { from, into, .. } => {
            format!("Error converting `{from}` into `{into}`")
        }
        other => one_line(&other.to_string()),
    }
}

/// Writes an exception that carries an error of SeaORM or sqlx as the line of the log.
fn line_of(exception: &Exception) -> String {
    if let Some(error) = exception.downcast_ref::<DbErr>() {
        return line_of_db(error);
    }
    exception
        .downcast_ref::<sqlx::Error>()
        .map_or_else(String::new, line_of_sqlx)
}

/// Answers errors of the database: `{ provide: APP_FILTER, use_class: OrmExceptionFilter }` (a filter for
/// `QueryFailedError`). The answer has no text of the database.
///
/// The log has no message of the server, which can quote values and input: for an error of the server it has the
/// kind, the code and, where the driver knows them, the table and the constraint. Texts that can quote a value or the
/// URL (a failed encoding, decoding, conversion or configuration) are left out, and control characters are escaped.
/// A `DbErr::Custom` or `DbErr::Migration` is logged with its text.
///
/// | Error | Answer |
/// |---|---|
/// | A unique key is taken | 409 "Already exists" |
/// | A foreign key is violated | 409 "Conflicts with related data" |
/// | `RecordNotFound`, `RecordNotUpdated`, `RowNotFound` | 404 "Not Found" |
/// | No connection: a closed or full pool, an I/O error, `57P..`, `53300` | 503 "Service Unavailable", logged at warn |
/// | Anything else | 500 "Internal server error", logged at error |
///
/// For a message of a microservice, the same text is an `RpcException`. Without this filter the core answers 500 and
/// logs the `Debug` text of the error, which for PostgreSQL has the values of the row.
pub struct OrmExceptionFilter;

impl Injectable for OrmExceptionFilter {
    type Dependencies = ();

    /// Creates the filter. Never fails.
    async fn inject((): ()) -> Result<Self> {
        Ok(Self)
    }
}

impl ExceptionFilter for OrmExceptionFilter {
    type Exception = Exception;

    /// Matches a `DbErr` or a `sqlx::Error`.
    fn matches(&self, exception: &Exception) -> bool {
        fault_of(exception).is_some()
    }

    /// Answers with the status and message of the table above, and logs what is worth a line.
    async fn catch(&self, exception: &Exception, host: &ArgumentsHost) -> Result<Reply> {
        let fault = fault_of(exception).unwrap_or(Fault::Other);
        match fault {
            Fault::Unavailable => {
                tracing::warn!("the database cannot be reached: {}", line_of(exception));
            }
            Fault::Other => tracing::error!("database error: {}", line_of(exception)),
            _ => {}
        }
        let (status, message) = fault.answer();
        if host.get_type() == ContextType::Rpc {
            return Err(RpcException::new(message).into());
        }
        let body: Value = [
            ("statusCode", Value::from(status.as_u16())),
            ("message", Value::from(message)),
        ]
        .into_iter()
        .collect();
        Ok(Reply::data(body).with_status(status))
    }
}

#[cfg(test)]
mod tests {
    use std::{borrow::Cow, error::Error, fmt, io, sync::Arc};

    use super::*;
    use sea_orm::{ConnAcquireErr, RuntimeErr};
    use sqlx::error::{DatabaseError, ErrorKind};

    /// OR-19: the errors that mean that there is no connection, which SQLite cannot be made to return.
    #[test]
    fn no_connection_is_unavailable() {
        let io = || sqlx::Error::Io(io::ErrorKind::ConnectionReset.into());
        let errors = [
            Exception::from(DbErr::ConnectionAcquire(ConnAcquireErr::Timeout)),
            Exception::from(DbErr::ConnectionAcquire(ConnAcquireErr::ConnectionClosed)),
            Exception::from(DbErr::Conn(RuntimeErr::Internal("gone".to_owned()))),
            Exception::from(DbErr::Query(RuntimeErr::SqlxError(io().into()))),
            Exception::from(io()),
            Exception::from(sqlx::Error::PoolTimedOut),
        ];
        for error in errors {
            assert_eq!(fault_of(&error), Some(Fault::Unavailable), "{error:?}");
        }
        let custom = Exception::from(DbErr::Custom("no".to_owned()));
        assert_eq!(fault_of(&custom), Some(Fault::Other));
    }

    /// An error of a server: its message quotes a value and has a line break.
    #[derive(Debug)]
    struct Refused;

    impl fmt::Display for Refused {
        /// Writes the message.
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.message())
        }
    }

    impl Error for Refused {}

    impl DatabaseError for Refused {
        /// Returns the message of MySQL 1366, with a forged line.
        fn message(&self) -> &str {
            "Incorrect integer value: 'value-of-the-row\nERROR forged' for column 'age'"
        }

        /// Returns the SQLSTATE.
        fn code(&self) -> Option<Cow<'_, str>> {
            Some(Cow::Borrowed("HY000"))
        }

        /// Returns the table.
        fn table(&self) -> Option<&str> {
            Some("users")
        }

        /// Returns a constraint with a line break, which a quoted identifier can have.
        fn constraint(&self) -> Option<&str> {
            Some("age\ncheck")
        }

        /// Returns the kind.
        fn kind(&self) -> ErrorKind {
            ErrorKind::CheckViolation
        }

        /// Returns itself.
        fn as_error(&self) -> &(dyn Error + Send + Sync + 'static) {
            self
        }

        /// Returns itself.
        fn as_error_mut(&mut self) -> &mut (dyn Error + Send + Sync + 'static) {
            self
        }

        /// Returns itself.
        fn into_error(self: Box<Self>) -> Box<dyn Error + Send + Sync + 'static> {
            self
        }
    }

    /// OR-21: of an error of the server, the log has the kind, code, table and constraint, on one line, and not the
    /// message.
    #[test]
    fn a_database_error_is_logged_without_its_message() {
        let refused = || sqlx::Error::Database(Box::new(Refused));
        let expected = "error returned from database: kind CheckViolation, code HY000, table users, \
                        constraint age\\ncheck";
        for exception in [
            Exception::from(refused()),
            Exception::from(DbErr::Exec(RuntimeErr::SqlxError(refused().into()))),
            Exception::from(DbErr::Query(RuntimeErr::SqlxError(refused().into()))),
        ] {
            assert_eq!(line_of(&exception), expected);
        }
    }

    /// OR-21: the texts that can quote a value or the URL are left out, and no other can start a line.
    #[test]
    fn other_errors_are_logged_without_values_and_on_one_line() {
        let source = || "value-of-the-row".into();
        for exception in [
            Exception::from(sqlx::Error::Decode(source())),
            Exception::from(sqlx::Error::Encode(source())),
            Exception::from(sqlx::Error::Configuration(source())),
            Exception::from(sqlx::Error::AnyDriverError(source())),
            Exception::from(sqlx::Error::ColumnDecode {
                index: "\"age\"".to_owned(),
                source: source(),
            }),
            Exception::from(DbErr::Type("value-of-the-row".to_owned())),
            Exception::from(DbErr::Json("value-of-the-row".to_owned())),
            Exception::from(DbErr::TryIntoErr {
                from: "i64",
                into: "u8",
                source: Arc::new(io::Error::other("value-of-the-row")),
            }),
        ] {
            let line = line_of(&exception);
            assert!(!line.contains("value-of-the-row"), "{line}");
        }
        for exception in [
            Exception::from(sqlx::Error::Protocol("one\r\ntwo".to_owned())),
            Exception::from(sqlx::Error::ColumnNotFound("one\ntwo".to_owned())),
            Exception::from(DbErr::Custom("one\ntwo".to_owned())),
            Exception::from(DbErr::Exec(RuntimeErr::Internal("one\ntwo".to_owned()))),
        ] {
            let line = line_of(&exception);
            assert!(line.contains("one") && line.contains("two"), "{line}");
            assert!(!line.chars().any(char::is_control), "{line:?}");
        }
    }
}
