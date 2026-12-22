//! Checking the URL and connecting, with retries.

use std::time::Duration;

use percent_encoding::percent_decode_str;
use sea_orm::{ConnectOptions, DatabaseConnection, DbErr, RuntimeErr};
use url::Url;

use crate::{OrmError, OrmOptions, options::DEFAULT_MAX_CONNECTIONS};

/// How long a connection lies idle in the pool before it is pinged when it is taken out again (OR-25).
const PING_AFTER_IDLE: Duration = Duration::from_secs(1);

/// The kind of database a URL names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `postgres://` and `postgresql://`.
    Postgres,
    /// `mysql://`.
    MySql,
    /// `sqlite:`.
    Sqlite,
}

impl Kind {
    /// Returns how the kind is written in text.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::MySql => "MySQL",
            Self::Sqlite => "SQLite",
        }
    }

    /// Returns the cargo feature of `pravel-orm` that builds the driver.
    fn feature(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::MySql => "mysql",
            Self::Sqlite => "sqlite",
        }
    }

    /// Tells whether the driver is built into this crate.
    fn is_built(self) -> bool {
        match self {
            Self::Postgres => cfg!(feature = "postgres"),
            Self::MySql => cfg!(feature = "mysql"),
            Self::Sqlite => cfg!(feature = "sqlite"),
        }
    }
}

/// Returns the kind of database a URL names, from its scheme alone, or `None` for an unknown scheme.
pub(crate) fn kind_of(url: &str) -> Option<Kind> {
    let (scheme, _) = url.split_once(':')?;
    match scheme.to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => Some(Kind::Postgres),
        "mysql" => Some(Kind::MySql),
        "sqlite" => Some(Kind::Sqlite),
        _ => None,
    }
}

/// The text of a URL that none of the three schemes starts.
const UNKNOWN_SCHEME: &str =
    "the URL of the database must start with `postgres://`, `mysql://` or `sqlite:`";

/// The text of an option that the driver refuses.
const REFUSED_OPTION: &str =
    "the URL of the database has an option that the driver does not accept";

/// Added to the text of a URL that cannot be parsed, for the characters that a password cannot hold as they are.
const PASSWORD_HINT: &str =
    "Characters such as `/`, `#` and `@` in a password are written as `%2F`, `%23` and `%40`";

/// Checks a URL before sqlx sees it: the scheme, the cargo feature, the syntax and TLS. A mistake here is never
/// tried again, and no text of it holds the URL. Returns the kind and the parsed URL.
pub(crate) fn check_url(text: &str) -> Result<(Kind, Url), OrmError> {
    let kind = kind_of(text).ok_or_else(|| OrmError::InvalidUrl(UNKNOWN_SCHEME.to_owned()))?;
    if !kind.is_built() {
        return Err(OrmError::MissingFeature(kind.feature()));
    }
    let url = Url::parse(text).map_err(|error| {
        let hint = if kind == Kind::Sqlite {
            String::new()
        } else {
            format!(". {PASSWORD_HINT}")
        };
        OrmError::InvalidUrl(format!(
            "the URL of the database is not valid: {error}{hint}"
        ))
    })?;
    if demands_tls(kind, &url) && !cfg!(feature = "tls") {
        return Err(OrmError::MissingFeature("tls"));
    }
    Ok((kind, url))
}

/// Tells whether the URL asks for an encrypted connection: `sslmode` of PostgreSQL, `ssl-mode` of MySQL.
fn demands_tls(kind: Kind, url: &Url) -> bool {
    let demanding: &[&str] = match kind {
        Kind::Postgres => &["require", "verify-ca", "verify-full"],
        Kind::MySql => &["required", "verify_ca", "verify_identity"],
        Kind::Sqlite => return false,
    };
    url.query_pairs().any(|(key, value)| {
        matches!(key.as_ref(), "sslmode" | "ssl-mode")
            && demanding.contains(&value.to_ascii_lowercase().as_str())
    })
}

/// Tells whether the URL names a database that lives in the connection.
fn in_memory(url: &Url) -> bool {
    url.as_str().contains(":memory:")
        || url
            .query_pairs()
            .any(|(key, value)| key == "mode" && value == "memory")
}

/// The texts that must never be written: the URL, the user and the password, as given and decoded.
struct Secrets(Vec<String>);

impl Secrets {
    /// Collects the secrets of a URL.
    fn of(text: &str, url: &Url) -> Self {
        let mut secrets = vec![text.to_owned(), url.as_str().to_owned()];
        for part in [url.username(), url.password().unwrap_or_default()] {
            if part.is_empty() {
                continue;
            }
            secrets.push(part.to_owned());
            // As sqlx decodes them: `%XX` only, so that a `+` stays a `+`.
            let decoded = percent_decode_str(part).decode_utf8_lossy();
            if decoded != part {
                secrets.push(decoded.into_owned());
            }
        }
        // sqlx also takes the user and the password as parameters of the URL.
        secrets.extend(url.query_pairs().filter_map(|(key, value)| {
            (matches!(key.as_ref(), "user" | "password") && !value.is_empty())
                .then(|| value.into_owned())
        }));
        // The longest first, so that the URL goes before the password inside it.
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        Self(secrets)
    }

    /// Replaces every secret in `text` with `***`.
    fn hide(&self, text: &str) -> String {
        let mut hidden = text.to_owned();
        for secret in &self.0 {
            hidden = hidden.replace(secret.as_str(), "***");
        }
        hidden
    }
}

/// Returns the sqlx error inside a SeaORM error, if there is one.
pub(crate) fn sqlx_error(error: &DbErr) -> Option<&sqlx::Error> {
    match error {
        DbErr::Conn(RuntimeErr::SqlxError(inner))
        | DbErr::Exec(RuntimeErr::SqlxError(inner))
        | DbErr::Query(RuntimeErr::SqlxError(inner)) => Some(inner),
        _ => None,
    }
}

/// Tells whether the driver refused an option of the URL.
fn is_refused(error: &DbErr) -> bool {
    matches!(sqlx_error(error), Some(sqlx::Error::Configuration(_)))
}

/// Tells whether the pool gave up waiting for a connection.
fn is_timeout(error: &DbErr) -> bool {
    matches!(sqlx_error(error), Some(sqlx::Error::PoolTimedOut))
        || matches!(
            error,
            DbErr::ConnectionAcquire(sea_orm::ConnAcquireErr::Timeout)
        )
}

/// Returns the reason of a failed attempt, in one line, without the URL.
fn describe(error: &DbErr, secrets: &Secrets, timeout: Duration) -> String {
    if is_timeout(error) {
        return format!(
            "no connection within {timeout:?}: the server is not reachable or still starting"
        );
    }
    let text = match sqlx_error(error) {
        Some(inner) => inner.to_string(),
        None => error.to_string(),
    };
    secrets.hide(&text)
}

/// Tells whether `connect_options` switches the ping on itself. `true` is also what SeaORM starts with, so the call
/// is made on options that have the ping off and are then thrown away.
fn asks_for_ping(options: &OrmOptions) -> bool {
    options.configure.as_ref().is_some_and(|configure| {
        let mut probe = ConnectOptions::new(options.url.clone());
        probe.test_before_acquire(false);
        configure(&mut probe);
        probe.get_test_before_acquire()
    })
}

/// Returns the settings of one attempt: those of `options`, then `connect_options`, then the default of the ping,
/// which only applies where `connect_options` did not choose (`asked` is the answer of [`asks_for_ping`]).
fn settings(options: &OrmOptions, kind: Kind, url: &Url, asked: bool) -> ConnectOptions {
    let mut connect = ConnectOptions::new(options.url.clone());
    connect.sqlx_logging(options.logging);
    connect.acquire_timeout(options.acquire_timeout);
    let default_size = if kind == Kind::Sqlite {
        1
    } else {
        DEFAULT_MAX_CONNECTIONS
    };
    connect.max_connections(options.max_connections.unwrap_or(default_size));
    if kind == Kind::Sqlite && in_memory(url) {
        // The data lives in the connection: it must neither expire nor be replaced. The ping of an idle connection is
        // off too, since a request that is dropped during it closes the connection.
        connect
            .idle_timeout(None::<Duration>)
            .max_lifetime(None::<Duration>)
            .test_before_acquire(false);
    }
    if let Some(configure) = &options.configure {
        configure(&mut connect);
    }
    // After `connect_options`: SeaORM cannot take a threshold back, and with one it ignores
    // `test_before_acquire(true)`. The ping that is still on here was chosen by nobody, unless `asked`.
    if connect.get_test_before_acquire() && !asked {
        connect.test_before_acquire_if_idle_for(PING_AFTER_IDLE);
    }
    connect
}

/// Connects to the database of `options`, trying again after a failure: `retry_attempts` in all, `retry_delay`
/// apart (`TypeOrmCoreModule.createDataSourceFactory`). Each failure but the last is logged at error, with the name
/// of the database. Fails with [`OrmError`]: at once for a URL that cannot be used, after the last attempt otherwise.
pub(crate) async fn connect(
    options: &OrmOptions,
    name: &str,
) -> Result<DatabaseConnection, OrmError> {
    let (kind, url) = check_url(&options.url)?;
    let secrets = Secrets::of(&options.url, &url);
    let attempts = options.retry_attempts.max(1);
    let asked = asks_for_ping(options);
    let mut number = 1;
    loop {
        let settings = settings(options, kind, &url, asked);
        let error = match sea_orm::Database::connect(settings).await {
            Ok(connection) => return Ok(connection),
            Err(error) => error,
        };
        if is_refused(&error) {
            return Err(OrmError::InvalidUrl(REFUSED_OPTION.to_owned()));
        }
        let reason = describe(&error, &secrets, options.acquire_timeout);
        if number >= attempts {
            let times = if attempts == 1 { "attempt" } else { "attempts" };
            return Err(OrmError::Connect(format!(
                "the database cannot be reached after {attempts} {times}: {reason}"
            )));
        }
        tracing::error!(
            "Unable to connect to the database `{name}`: {reason}. Retrying ({number})..."
        );
        tokio::time::sleep(options.retry_delay).await;
        number += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns whether the ping of every acquire is on, and the idle threshold, as one attempt would use them.
    fn ping_of(options: &OrmOptions) -> (bool, Option<Duration>) {
        let (kind, url) = check_url(&options.url).unwrap();
        let settings = settings(options, kind, &url, asks_for_ping(options));
        (
            settings.get_test_before_acquire(),
            settings.get_test_before_acquire_if_idle_for(),
        )
    }

    /// Returns the options of a database in a file, which needs no server.
    fn file() -> OrmOptions {
        OrmOptions::new("sqlite://unused.sqlite")
    }

    /// OR-25: a connection is pinged only after one second idle, also with a `connect_options` about something else.
    #[cfg(feature = "sqlite")]
    #[test]
    fn a_connection_is_pinged_after_a_second_idle() {
        let default = (false, Some(Duration::from_secs(1)));
        assert_eq!(ping_of(&file()), default);
        let other = file().connect_options(|connect| {
            connect.max_connections(3);
        });
        assert_eq!(ping_of(&other), default);
        #[cfg(feature = "postgres")]
        assert_eq!(
            ping_of(&OrmOptions::new("postgres://localhost/db")),
            default
        );
        #[cfg(feature = "mysql")]
        assert_eq!(ping_of(&OrmOptions::new("mysql://localhost/db")), default);
    }

    /// OR-25: what `connect_options` says about the ping wins: always, never, or its own threshold.
    #[cfg(feature = "sqlite")]
    #[test]
    fn connect_options_decides_about_the_ping() {
        for value in [true, false] {
            let options = file().connect_options(move |connect| {
                connect.test_before_acquire(value);
            });
            assert_eq!(ping_of(&options), (value, None));
        }
        let own = file().connect_options(|connect| {
            connect.test_before_acquire_if_idle_for(Duration::from_secs(30));
        });
        assert_eq!(ping_of(&own), (false, Some(Duration::from_secs(30))));
    }

    /// OR-5 and OR-25: in memory there is no ping at all, unless `connect_options` asks for it.
    #[cfg(feature = "sqlite")]
    #[test]
    fn in_memory_is_not_pinged() {
        let memory = OrmOptions::new("sqlite::memory:");
        assert_eq!(ping_of(&memory), (false, None));
        let asked = memory.connect_options(|connect| {
            connect.test_before_acquire(true);
        });
        assert_eq!(ping_of(&asked), (true, None));
    }

    /// OR-23: the reason of a failed attempt has no URL, user or password, however they are written.
    #[test]
    fn secrets_are_hidden_in_a_reason() {
        let text = "postgres://ada:pa%40ss@localhost/db?password=other-secret";
        let url = Url::parse(text).unwrap();
        let secrets = Secrets::of(text, &url);
        let reason = secrets.hide(&format!("{text} ada pa%40ss pa@ss other-secret"));
        assert_eq!(reason, "*** *** *** *** ***");
    }

    /// OR-23: a `+` in a user or password is a `+`, so the decoded form that a server names is hidden.
    #[test]
    fn a_plus_is_not_a_space() {
        let text = "postgres://svc+app%40corp:pa+ss%21@localhost/db";
        let url = Url::parse(text).unwrap();
        let secrets = Secrets::of(text, &url);
        let reason =
            secrets.hide("password authentication failed for user \"svc+app@corp\": pa+ss!");
        assert_eq!(
            reason,
            "password authentication failed for user \"***\": ***"
        );
    }
}
