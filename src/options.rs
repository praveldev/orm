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
    /// (`migrationsRun`). Without this call, nothing changes the tables. An error stops the start.
    ///
    /// It runs once, and is not repeated after an error. Nodes that start together all run it: `sqlx::migrate!` takes
    /// a lock, `sea-orm-migration` does not, so give it a lock of your own or run it from the deployment.
    pub fn migrations_run<F, Fut>(mut self, run: F) -> Self
    where
        F: Fn(DatabaseConnection) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        self.migrations = Some(Arc::new(move |connection| Box::pin(run(connection))));
        self
    }
}

impl fmt::Debug for OrmOptions {
    /// Writes the kind of database and the limits. The URL, the user and the password are left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OrmOptions")
            .field("database", &kind_of(&self.url).map(|kind| kind.name()))
            .field("max_connections", &self.max_connections)
            .field("acquire_timeout", &self.acquire_timeout)
            .field("retry_attempts", &self.retry_attempts)
            .field("retry_delay", &self.retry_delay)
            .field("logging", &self.logging)
            .field("migrations_run", &self.migrations.is_some())
            .finish_non_exhaustive()
    }
}
