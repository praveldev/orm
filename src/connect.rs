//! Checking the URL and connecting, with retries.

#[cfg(feature = "migrations")]
use std::{net::IpAddr, path::PathBuf};

use std::time::Duration;

use percent_encoding::percent_decode_str;
use sea_orm::{ConnectOptions, DatabaseConnection, DbErr, RuntimeErr};
use url::Url;

#[cfg(feature = "migrations")]
use sea_orm::DatabaseConnectionType;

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

/// Returns the name of the file of a SQLite URL, as sqlx reads it: empty, or `:memory:`, for none.
#[cfg(feature = "migrations")]
fn sqlite_file(text: &str) -> String {
    let rest = text.split_once(':').map_or("", |(_, rest)| rest);
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let file = rest.split_once('?').map_or(rest, |(file, _)| file);
    percent_decode_str(file).decode_utf8_lossy().into_owned()
}

/// Returns the name of the file that SQLite opens for a URL. sqlx has SQLite read a name that begins with `file:` as a
/// URI, which has an authority, parameters and `%..` of its own.
#[cfg(feature = "migrations")]
fn sqlite_name_on_disk(text: &str) -> String {
    on_disk(sqlite_file(text))
}

/// Returns the file that SQLite opens for a name that a driver has: a `file:` URI is read as one.
#[cfg(feature = "migrations")]
fn on_disk(file: String) -> String {
    let file = match file.strip_prefix("file:") {
        Some(uri) => {
            let path = match uri.strip_prefix("//") {
                Some(rest) => {
                    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
                    if authority.is_empty() || authority.eq_ignore_ascii_case("localhost") {
                        path
                    } else {
                        uri
                    }
                }
                None => uri,
            };
            let path = path.split(['?', '#']).next().unwrap_or_default();
            percent_decode_str(path).decode_utf8_lossy().into_owned()
        }
        None => file,
    };
    // SQLite on Windows reads `/C:/..` as `C:/..`.
    match file.strip_prefix('/') {
        Some(rest) if cfg!(windows) && rest.chars().nth(1) == Some(':') => rest.to_owned(),
        _ => file,
    }
}

/// Returns where the file of a SQLite URL is, a relative one in the current folder.
#[cfg(feature = "migrations")]
pub(crate) fn sqlite_path(text: &str) -> PathBuf {
    let path = PathBuf::from(sqlite_name_on_disk(text));
    match std::env::current_dir() {
        Ok(folder) => folder.join(path),
        Err(_) => path,
    }
}

/// Tells whether the file of a SQLite URL may be named: not with an `@` in it, as when the URL was written like that of
/// a server, with a user and a password.
#[cfg(feature = "migrations")]
pub(crate) fn may_name_file(text: &str) -> bool {
    !sqlite_name_on_disk(text).contains('@')
}

/// Tells whether nothing of the database is left when the connection closes: in memory, or a temporary file of SQLite.
#[cfg(feature = "migrations")]
pub(crate) fn is_temporary(kind: Kind, text: &str, url: &Url) -> bool {
    kind == Kind::Sqlite
        && (in_memory(url) || matches!(sqlite_file(text).as_str(), "" | ":memory:"))
}

/// Tells whether an `@` stands behind the start of the path, parameters or fragment. A `/`, `?` or `#` in a password
/// that is not written as `%2F`, `%3F` or `%23` does that, and then a part of the password is read as the database.
#[cfg(feature = "migrations")]
fn is_mistyped(text: &str) -> bool {
    let rest = text.split_once(':').map_or("", |(_, rest)| rest);
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    rest.find(['/', '?', '#'])
        .and_then(|start| rest.get(start..))
        .is_some_and(|behind| behind.contains('@'))
}

/// Returns what a command calls the database: the name of the file of SQLite, the database of a server. Never a host,
/// user or password. `None` when the URL names none, or looks as if a part of the password were read as the name.
#[cfg(feature = "migrations")]
pub(crate) fn database_name(kind: Kind, text: &str, url: &Url) -> Option<String> {
    let name = if kind == Kind::Sqlite {
        if !may_name_file(text) {
            return None;
        }
        let file = sqlite_name_on_disk(text);
        file.rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_owned()
    } else {
        if url.cannot_be_a_base() || url.fragment().is_some() || is_mistyped(text) {
            return None;
        }
        let parameter = url
            .query_pairs()
            .filter(|(key, _)| kind == Kind::Postgres && key == "dbname")
            .last()
            .map(|(_, value)| value.into_owned());
        parameter.unwrap_or_else(|| {
            // As sqlx does, without every `/` at the start.
            let path = url.path().trim_start_matches('/');
            if path.contains('/') {
                return String::new();
            }
            percent_decode_str(path).decode_utf8_lossy().into_owned()
        })
    };
    // A name with an `@` may be a whole URL, with its password, put where the name belongs.
    (!name.is_empty() && !name.contains('@')).then(|| name.replace(char::is_control, "?"))
}

/// Tells whether a URL names a database on this machine: a file of SQLite, or `localhost`, `127.0.0.0/8`, `::1` or a
/// socket, in the URL and in its parameters `host` and `hostaddr`. A PostgreSQL URL without a host is not local, since
/// `PGHOST` may name one.
#[cfg(feature = "migrations")]
pub(crate) fn is_local(kind: Kind, url: &Url) -> bool {
    if kind == Kind::Sqlite {
        return true;
    }
    let mut hosts: Vec<String> = url
        .host_str()
        .map(|host| percent_decode_str(host).decode_utf8_lossy().into_owned())
        .into_iter()
        .chain(parameters(url, &["host", "hostaddr"]))
        .filter(|host| !host.is_empty())
        .collect();
    if hosts.is_empty() {
        return kind == Kind::MySql;
    }
    // sqlx connects to this address, whatever host the URL names.
    if kind == Kind::Postgres {
        hosts.extend(std::env::var("PGHOSTADDR").ok());
    }
    hosts.iter().all(|host| {
        let address = host.trim_start_matches('[').trim_end_matches(']');
        host.starts_with('/')
            || host.eq_ignore_ascii_case("localhost")
            || address
                .parse::<IpAddr>()
                .is_ok_and(|address| address.is_loopback())
    })
}

/// Tells whether the connection is to the database that the URL `text` names, `database` being that name. The driver
/// may have been told otherwise with `map_sqlx_*_opts`, so what it opened is compared: for SQLite the whole path of the
/// file, for PostgreSQL the socket, host, address, port and name of the database, which with `local` must also be on
/// this machine. `false` for MySQL and when that cannot be told.
#[cfg(feature = "migrations")]
pub(crate) fn is_opened_as_named(
    connection: &DatabaseConnection,
    text: &str,
    database: &str,
    local: bool,
) -> bool {
    match &connection.inner {
        #[cfg(feature = "sqlite")]
        DatabaseConnectionType::SqlxSqlitePoolConnection(_) => {
            // A file of SQLite has no name apart from its path.
            let _ = (database, local);
            let pool = connection.get_sqlite_connection_pool();
            let options = pool.connect_options();
            let opened = on_disk(options.get_filename().to_string_lossy().into_owned());
            let whole = |path: PathBuf| std::fs::canonicalize(path).ok();
            let opened = whole(PathBuf::from(opened));
            opened.is_some() && opened == whole(sqlite_path(text))
        }
        #[cfg(feature = "postgres")]
        DatabaseConnectionType::SqlxPostgresPoolConnection(_) => {
            let options = connection.get_postgres_connection_pool().connect_options();
            <sqlx::postgres::PgConnectOptions as std::str::FromStr>::from_str(text)
                .is_ok_and(|named| is_same_server(&options, &named, database, local))
        }
        _ => false,
    }
}

/// Tells whether the driver with the options `opened` reaches the server and database of `named`, and, with `local`,
/// one on this machine.
#[cfg(all(feature = "migrations", feature = "postgres"))]
fn is_same_server(
    opened: &sqlx::postgres::PgConnectOptions,
    named: &sqlx::postgres::PgConnectOptions,
    database: &str,
    local: bool,
) -> bool {
    let address = address_of(opened);
    let is_socket = opened.get_socket().is_some() || opened.get_host().starts_with('/');
    let is_local = is_socket || {
        // sqlx connects to the address when there is one, whatever the host is.
        let host = address.as_deref().unwrap_or(opened.get_host());
        let host = host.trim_start_matches('[').trim_end_matches(']');
        host.eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok_and(|host| host.is_loopback())
    };
    opened.get_database() == Some(database)
        && opened.get_socket() == named.get_socket()
        && opened.get_host() == named.get_host()
        && opened.get_port() == named.get_port()
        && address == address_of(named)
        && (is_local || !local)
}

/// Returns the `hostaddr` of the options, which has no getter.
#[cfg(all(feature = "migrations", feature = "postgres"))]
fn address_of(options: &sqlx::postgres::PgConnectOptions) -> Option<String> {
    use sqlx::ConnectOptions as _;

    // With a host and a user that make a URL whatever they were: sqlx panics on one that it cannot write.
    let url = options
        .clone()
        .host("localhost")
        .username("user")
        .to_url_lossy();
    url.query_pairs()
        .find(|(key, _)| key == "hostaddr")
        .map(|(_, value)| value.into_owned())
}

/// Returns the values of the parameters of a URL that have one of the names.
#[cfg(feature = "migrations")]
fn parameters<'a>(url: &'a Url, names: &'a [&str]) -> impl Iterator<Item = String> + 'a {
    url.query_pairs()
        .filter(|(key, _)| names.contains(&key.as_ref()))
        .map(|(_, value)| value.into_owned())
}

/// What must never be written: the URL and the password wherever they are, and names, such as the user, where they are
/// words of their own.
pub(crate) struct Secrets {
    /// The URL and the password, as given and decoded.
    texts: Vec<String>,
    /// The user, and for a command the hosts.
    names: Vec<String>,
}

impl Secrets {
    /// Collects the secrets of a URL.
    pub(crate) fn of(text: &str, url: &Url) -> Self {
        let mut secrets = Self {
            texts: vec![text.to_owned(), url.as_str().to_owned()],
            names: Vec::new(),
        };
        for (part, is_name) in [
            (url.username(), true),
            (url.password().unwrap_or_default(), false),
        ] {
            if part.is_empty() {
                continue;
            }
            let list = if is_name {
                &mut secrets.names
            } else {
                &mut secrets.texts
            };
            list.push(part.to_owned());
            // As sqlx decodes them: `%XX` only, so that a `+` stays a `+`.
            let decoded = percent_decode_str(part).decode_utf8_lossy();
            if decoded != part {
                list.push(decoded.into_owned());
            }
        }
        // sqlx also takes the user and the password as parameters of the URL.
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "user" if !value.is_empty() => secrets.names.push(value.into_owned()),
                "password" if !value.is_empty() => secrets.texts.push(value.into_owned()),
                _ => {}
            }
        }
        secrets.sort();
        secrets
    }

    /// Puts the longest first, so that a secret goes before one inside it.
    fn sort(&mut self) {
        for list in [&mut self.texts, &mut self.names] {
            list.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        }
    }

    /// Adds where the database is, which a command does not print either: the hosts and sockets of the URL, and the
    /// host and user that the driver takes when the URL names none, such as those of `PGHOST` and `PGUSER`.
    #[cfg(feature = "migrations")]
    pub(crate) fn with_server(
        mut self,
        kind: Kind,
        // Only a driver reads it.
        #[cfg_attr(
            not(any(feature = "postgres", feature = "mysql")),
            allow(unused_variables)
        )]
        text: &str,
        url: &Url,
    ) -> Self {
        // A SQLite URL has folders where the others have a host.
        if kind == Kind::Sqlite {
            return self;
        }
        for value in url
            .host_str()
            .map(str::to_owned)
            .into_iter()
            .chain(parameters(url, &["host", "hostaddr", "socket"]))
        {
            self.add(&value);
        }
        #[cfg(feature = "postgres")]
        if kind == Kind::Postgres {
            if let Ok(driver) = text.parse::<sqlx::postgres::PgConnectOptions>() {
                self.add_postgres(&driver);
            }
            self.add(&std::env::var("PGHOSTADDR").unwrap_or_default());
        }
        #[cfg(feature = "mysql")]
        if kind == Kind::MySql
            && let Ok(driver) = text.parse::<sqlx::mysql::MySqlConnectOptions>()
        {
            self.add_mysql(&driver);
        }
        self
    }

    /// Adds what the pool of a connection was opened with, which `map_sqlx_*_opts` may have changed.
    #[cfg(feature = "migrations")]
    pub(crate) fn with_pool(
        #[allow(unused_mut)] mut self,
        // Only a server has something to add.
        #[cfg_attr(
            not(any(feature = "postgres", feature = "mysql")),
            allow(unused_variables)
        )]
        connection: &DatabaseConnection,
    ) -> Self {
        #[cfg(feature = "postgres")]
        if let DatabaseConnectionType::SqlxPostgresPoolConnection(_) = connection.inner {
            let pool = connection.get_postgres_connection_pool();
            self.add_postgres(&pool.connect_options());
        }
        #[cfg(feature = "mysql")]
        if let DatabaseConnectionType::SqlxMySqlPoolConnection(_) = connection.inner {
            let pool = connection.get_mysql_connection_pool();
            self.add_mysql(&pool.connect_options());
        }
        self
    }

    /// Adds the host, socket and user of the driver of PostgreSQL.
    #[cfg(all(feature = "migrations", feature = "postgres"))]
    fn add_postgres(&mut self, driver: &sqlx::postgres::PgConnectOptions) {
        self.add(driver.get_host());
        self.add(driver.get_username());
        if let Some(socket) = driver.get_socket() {
            self.add(&socket.to_string_lossy());
        }
    }

    /// Adds the host, socket and user of the driver of MySQL.
    #[cfg(all(feature = "migrations", feature = "mysql"))]
    fn add_mysql(&mut self, driver: &sqlx::mysql::MySqlConnectOptions) {
        self.add(driver.get_host());
        self.add(driver.get_username());
        if let Some(socket) = driver.get_socket() {
            self.add(&socket.to_string_lossy());
        }
    }

    /// Adds a name to hide, also decoded and without the brackets of an IPv6 address.
    #[cfg(feature = "migrations")]
    fn add(&mut self, value: &str) {
        let decoded = percent_decode_str(value).decode_utf8_lossy();
        let bare = value.trim_start_matches('[').trim_end_matches(']');
        for secret in [value, decoded.as_ref(), bare] {
            if !secret.is_empty() {
                self.names.push(secret.to_owned());
            }
        }
        self.sort();
    }

    /// Hides the secrets in a text that a command prints, and replaces what rustls says about a certificate, which
    /// lists the names of the server.
    #[cfg(feature = "migrations")]
    pub(crate) fn hide_for_command(&self, text: &str) -> String {
        // Looked for before anything is hidden, which may change the words of it.
        match text.split_once("invalid peer certificate") {
            Some((before, _)) => format!(
                "{}the certificate of the server was not accepted: check `sslmode` and `sslrootcert` of the URL, and the \
                 host that it names",
                self.hide(before)
            ),
            None => self.hide(text),
        }
    }

    /// Replaces every secret in `text` with `***`.
    pub(crate) fn hide(&self, text: &str) -> String {
        let mut hidden = text.to_owned();
        for secret in &self.texts {
            hidden = hidden.replace(secret.as_str(), "***");
        }
        for name in &self.names {
            hidden = replace_word(&hidden, name);
        }
        hidden
    }
}

/// Replaces `word` with `***` where no letter, digit or `_` stands next to it, so that a host `db` leaves `dbname` as
/// it is.
fn replace_word(text: &str, word: &str) -> String {
    let is_of_a_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut replaced = String::new();
    let mut done = 0;
    for (at, found) in text.match_indices(word) {
        let end = at + found.len();
        let before = text.get(..at).and_then(|text| text.chars().next_back());
        let after = text.get(end..).and_then(|text| text.chars().next());
        if before.is_some_and(is_of_a_word) || after.is_some_and(is_of_a_word) {
            continue;
        }
        replaced.push_str(text.get(done..at).unwrap_or_default());
        replaced.push_str("***");
        done = end;
    }
    replaced.push_str(text.get(done..).unwrap_or_default());
    replaced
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
    /// A driver that was told another server, address, port or database is not the one of the URL.
    #[cfg(all(feature = "migrations", feature = "postgres"))]
    #[test]
    fn a_driver_that_was_told_otherwise() {
        use sqlx::postgres::PgConnectOptions;

        use super::is_same_server;

        let url = "postgres://someone:secret@localhost:5432/shop";
        let named: PgConnectOptions = url.parse().unwrap();
        assert!(is_same_server(&named, &named, "shop", true));
        let live = std::net::IpAddr::from([10, 0, 0, 7]);
        for opened in [
            named.clone().host("db.example.com"),
            named.clone().hostaddr(live),
            named.clone().port(6000),
            named.clone().database("other"),
            named.clone().socket("/var/run/postgresql"),
        ] {
            assert!(!is_same_server(&opened, &named, "shop", true), "{opened:?}");
        }
        // What the URL itself says is compared too, and must be on this machine for `local`.
        let away: PgConnectOptions = format!("{url}?hostaddr=10.0.0.7").parse().unwrap();
        assert!(!is_same_server(&away, &away, "shop", true));
        assert!(is_same_server(&away, &away, "shop", false));
    }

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

    /// CO6: the name of a database is its file or the last part of the URL, and never something of the user.
    #[cfg(feature = "migrations")]
    #[test]
    fn a_database_is_named_without_secrets() {
        let name = |kind, text: &str| database_name(kind, text, &Url::parse(text).unwrap());
        let some = |text: &str| Some(text.to_owned());
        let postgres = Kind::Postgres;
        assert_eq!(
            name(postgres, "postgres://ada:pw@host:5432/shop?sslmode=disable"),
            some("shop")
        );
        assert_eq!(
            name(postgres, "postgres://ada:pw@host/a?dbname=b"),
            some("b")
        );
        assert_eq!(name(postgres, "postgres://ada:pw@host"), None);
        // A `/`, `?` or `#` in a password that is not written as `%..` moves the rest of it out of the password.
        for text in [
            "postgres://ada:12/pw@host/shop",
            "postgres://ada:12/secret#x@host/shop",
            "postgres://ada:/secret?x@host/shop",
            "postgres://ada:12#secret@host/shop",
            "postgres://ada:12?secret@host/shop",
            "postgres://ada:pa@ss/word@host/shop",
            "postgres://ada:12/secret#x",
            "postgres:secret",
        ] {
            assert_eq!(name(postgres, text), None, "{text}");
        }
        assert_eq!(name(postgres, "postgres://ada:pw@host//shop"), some("shop"));
        assert_eq!(
            name(Kind::MySql, "mysql://ada:pw@host/my%20shop"),
            some("my shop")
        );
        for text in [
            "sqlite:app.db?mode=rwc",
            "sqlite://data/app.db",
            "sqlite:data\\app.db",
        ] {
            assert_eq!(name(Kind::Sqlite, text), some("app.db"), "{text}");
        }
        for text in [
            "sqlite::memory:",
            "sqlite://",
            "sqlite:%3Amemory%3A",
            "sqlite:a?mode=memory",
        ] {
            let url = Url::parse(text).unwrap();
            assert!(is_temporary(Kind::Sqlite, text, &url), "{text}");
        }
    }

    /// 2.4: what counts as this machine.
    #[cfg(feature = "migrations")]
    #[test]
    fn what_is_local() {
        let local = |kind, text: &str| is_local(kind, &Url::parse(text).unwrap());
        for text in [
            "postgres://localhost/a",
            "postgres://LocalHost:5432/a",
            "postgres://127.0.0.1/a",
            "postgres://127.8.9.1/a",
            "postgres://[::1]/a",
            "postgres://%2Fvar%2Frun%2Fpostgresql/a",
            "postgres:///a?host=/var/run/postgresql",
        ] {
            assert!(local(Kind::Postgres, text), "{text}");
        }
        for text in [
            "postgres:///a",
            "postgres://db.internal/a",
            "postgres://10.0.0.1/a",
            "postgres://localhost.example.com/a",
            "postgres://localhost/a?host=db.internal",
            "postgres://localhost/a?hostaddr=10.0.0.1",
            "postgres://db.internal/a?host=localhost",
        ] {
            assert!(!local(Kind::Postgres, text), "{text}");
        }
        assert!(local(Kind::MySql, "mysql:///a?socket=/tmp/mysql.sock"));
        assert!(!local(
            Kind::MySql,
            "mysql://db.internal/a?socket=/tmp/mysql.sock"
        ));
        assert!(local(Kind::Sqlite, "sqlite://data/app.db"));
    }

    /// CO6: what a command prints has no host or socket, and no name of a certificate.
    #[cfg(feature = "migrations")]
    #[test]
    fn a_command_hides_the_server() {
        let text = "mysql://ada:pw@db.internal/shop?socket=%2Ftmp%2Fmy.sock";
        let url = Url::parse(text).unwrap();
        let secrets = Secrets::of(text, &url).with_server(Kind::MySql, text, &url);
        let hidden = secrets.hide_for_command("no db.internal at /tmp/my.sock for ada");
        assert_eq!(hidden, "no *** at *** for ***");
        let text = "postgres://[::1]:5432/shop?host=other.internal&hostaddr=10.1.2.3";
        let url = Url::parse(text).unwrap();
        let secrets = Secrets::of(text, &url).with_server(Kind::Postgres, text, &url);
        let hidden = secrets.hide_for_command("::1 other.internal 10.1.2.3");
        assert_eq!(hidden, "*** *** ***");
        let hidden = secrets.hide_for_command(
            "error: invalid peer certificate: certificate is only valid for DnsName(\"a.example\")",
        );
        assert!(
            hidden.starts_with("error: the certificate of the server"),
            "{hidden}"
        );
        assert!(!hidden.contains("a.example"), "{hidden}");
    }

    /// CO6: a host or user is hidden as a word of its own, not inside another one.
    #[test]
    fn names_are_hidden_as_words() {
        let hidden = |text: &str| replace_word(text, "db");
        assert_eq!(
            hidden("db: no db, 'db'@db.local"),
            "***: no ***, '***'@***.local"
        );
        assert_eq!(hidden("dbname mongodb db_1 adb"), "dbname mongodb db_1 adb");
    }

    /// The file of a URI is the one that SQLite opens.
    #[cfg(feature = "migrations")]
    #[test]
    fn the_file_of_a_uri() {
        let windows = if cfg!(windows) {
            "C:/data/app.db"
        } else {
            "/C:/data/app.db"
        };
        for (text, file) in [
            ("sqlite:file:///C:/data/app.db", windows),
            ("sqlite:file://localhost/data/app.db", "/data/app.db"),
            ("sqlite:file:my%2520app.db", "my app.db"),
            ("sqlite:file:app.db%3Fcache=shared", "app.db"),
            ("sqlite:my%2520app.db", "my%20app.db"),
        ] {
            assert_eq!(sqlite_name_on_disk(text), file, "{text}");
        }
    }

    /// A URL written like that of a server has a password in what SQLite takes for folders: nothing of it is named.
    #[cfg(feature = "migrations")]
    #[test]
    fn a_name_with_a_password_is_not_shown() {
        let text = "sqlite://scott:tiger@host/shop.db";
        assert!(!may_name_file(text));
        let name = |kind, text: &str| database_name(kind, text, &Url::parse(text).unwrap());
        assert_eq!(name(Kind::Sqlite, text), None);
        let text = "postgres://localhost/a?dbname=postgres%3A%2F%2Fada%3Apw%40host%2Fshop";
        assert_eq!(name(Kind::Postgres, text), None);
        assert_eq!(name(Kind::MySql, "mysql://host/ada%3Apw%40shop"), None);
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
