//! Connecting while the module is created, retries, overrides, several databases and shutdown (OR-1 to OR-7, OR-15).

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use common::{Folder, MainDb, Users, capture_log, database, log, named};
use pravel::{Factory, ModuleOptions, prelude::*};
use pravel_orm::{Database, OrmError, OrmModule, OrmOptions, sea_orm};
use pravel_testing::Test;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbErr};
use sea_orm_migration::{MigratorTrait, prelude::*};
use tokio::sync::{Notify, Semaphore};

/// Returns the options of a database that cannot be opened: its folder does not exist.
fn unusable() -> OrmOptions {
    OrmOptions::new("sqlite:///pravel-orm-no-such-folder/db.sqlite")
        .retry_attempts(1)
        .acquire_timeout(Duration::from_secs(1))
}

/// A marker whose database cannot be opened.
struct BrokenDb;

impl ModuleOptions for BrokenDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns options that fail at once.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(unusable())
    }
}

/// A module on a database that cannot be opened.
#[module(imports = [OrmModule<BrokenDb>])]
struct BrokenModule;

/// OR-X11: a database that cannot be opened stops the start, and the error names the module.
#[tokio::test]
async fn a_database_that_cannot_be_opened_stops_the_start() {
    let error = Factory::create_application_context::<BrokenModule>()
        .await
        .err()
        .unwrap();
    let text = error.to_string();
    assert!(text.contains("OrmModule<BrokenDb>"), "{text}");
    assert!(
        text.contains("the database cannot be reached after 1 attempt: "),
        "{text}"
    );
}

/// OR-1: an overridden database connects to nothing.
#[tokio::test]
async fn an_override_connects_to_nothing() {
    let replacement: Arc<Database<BrokenDb>> = Arc::new(Database::from_connection(
        database().await.connection().clone(),
    ));
    let module = Test::create_testing_module::<BrokenModule>()
        .override_provider::<Database<BrokenDb>>()
        .use_value(replacement.clone())
        .compile()
        .await
        .unwrap();
    let found = module.get::<Database<BrokenDb>>().unwrap();
    assert!(Arc::ptr_eq(&found, &replacement));
}

/// The first of two databases of one application.
struct FirstDb;

/// The second of two databases of one application.
struct SecondDb;

impl ModuleOptions for FirstDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with the tables.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(common::memory_options())
    }
}

impl ModuleOptions for SecondDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with the tables, at the same URL as the first.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(common::memory_options())
    }
}

/// A second module that imports the first database.
#[module(imports = [OrmModule<FirstDb>])]
struct OtherModule;

/// An application with two databases, the first imported twice.
#[module(imports = [OrmModule<FirstDb>, OrmModule<SecondDb>, OtherModule])]
struct TwoDatabases;

/// OR-6: two markers are two pools, also with the same URL; one marker is one pool.
#[tokio::test]
async fn two_markers_are_two_databases() {
    let module = Test::create_testing_module::<TwoDatabases>()
        .compile()
        .await
        .unwrap();
    let first = module.get::<Database<FirstDb>>().unwrap();
    let second = module.get::<Database<SecondDb>>().unwrap();
    first
        .repository::<common::user::Entity>()
        .insert(named("Ada"))
        .await
        .unwrap();
    let in_second = second
        .repository::<common::user::Entity>()
        .count()
        .await
        .unwrap();
    assert_eq!(in_second, 0);
}

/// A marker for the test of the retries.
struct RetryDb;

/// OR-3: a failed attempt is logged and tried again, until one succeeds.
#[tokio::test]
async fn a_failed_attempt_is_tried_again() {
    capture_log();
    let folder = Folder::missing("retry");
    let path = folder.0.clone();
    let attempts = Arc::new(AtomicU32::new(0));
    let counted = attempts.clone();
    let options = OrmOptions::new(folder.url("db.sqlite"))
        .retry_delay(Duration::from_millis(1))
        .connect_options(move |_| {
            // The folder is there from the third attempt on. The call before the first attempt is number 0.
            if counted.fetch_add(1, Ordering::SeqCst) == 3 {
                std::fs::create_dir_all(&path).unwrap();
            }
        });
    Database::<RetryDb>::connect(&options).await.unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 4);
    let log = log();
    let lines: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("Unable to connect to the database `RetryDb`: "))
        .collect();
    assert_eq!(lines.len(), 2, "{log}");
    assert!(lines.first().unwrap().contains("Retrying (1)..."), "{log}");
    assert!(lines.last().unwrap().contains("Retrying (2)..."), "{log}");
    assert!(lines.iter().all(|line| line.contains("ERROR")), "{log}");
}

/// OR-3: after `retry_attempts` attempts the start fails; 0 counts as 1.
#[tokio::test]
async fn the_attempts_are_counted() {
    for (asked, made) in [(0, 1), (1, 1), (4, 4)] {
        let attempts = Arc::new(AtomicU32::new(0));
        let counted = attempts.clone();
        let options = unusable()
            .retry_attempts(asked)
            .retry_delay(Duration::from_millis(1))
            .connect_options(move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
            });
        let error = Database::<BrokenDb>::connect(&options).await.unwrap_err();
        assert!(
            matches!(error.downcast_ref::<OrmError>(), Some(OrmError::Connect(_))),
            "{error:?}"
        );
        // One call more than attempts: the one that looks for the ping.
        assert_eq!(
            attempts.load(Ordering::SeqCst),
            made + 1,
            "asked for {asked}"
        );
    }
}

/// Connects to a closed local port and checks the text of OR-4 and OR-X11.
#[cfg(any(feature = "postgres", feature = "mysql"))]
async fn refused(scheme: &str) {
    // The port was free a moment ago and nothing listens on it.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let options = OrmOptions::new(format!("{scheme}://ada:s3cret@127.0.0.1:{port}/db"))
        .retry_attempts(2)
        .retry_delay(Duration::from_millis(1))
        .acquire_timeout(Duration::from_millis(50));
    let error = Database::<BrokenDb>::connect(&options).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "the database cannot be reached after 2 attempts: no connection within 50ms: \
         the server is not reachable or still starting"
    );
}

/// OR-4: a PostgreSQL server that is not there.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn a_missing_postgres_server() {
    refused("postgres").await;
}

/// OR-4: a MySQL server that is not there.
#[cfg(feature = "mysql")]
#[tokio::test]
async fn a_missing_mysql_server() {
    refused("mysql").await;
}

/// OR-5: in memory there is one connection, which never expires and is not pinged away.
#[tokio::test]
async fn the_connection_in_memory_never_expires() {
    for url in ["sqlite::memory:", "sqlite://some-name?mode=memory"] {
        let db = Database::<MainDb>::connect(&OrmOptions::new(url))
            .await
            .unwrap();
        let pool = db.sqlite_pool().unwrap().options();
        assert_eq!(pool.get_max_connections(), 1, "{url}");
        assert_eq!(pool.get_idle_timeout(), None, "{url}");
        assert_eq!(pool.get_max_lifetime(), None, "{url}");
        assert!(!pool.get_test_before_acquire(), "{url}");
    }
}

/// The settings of the options reach the pool, and `connect_options` wins over them.
#[tokio::test]
async fn the_options_reach_the_pool() {
    let folder = Folder::new("options");
    let options = OrmOptions::new(folder.url("db.sqlite"))
        .acquire_timeout(Duration::from_secs(2))
        .max_connections(3);
    let db = Database::<MainDb>::connect(&options).await.unwrap();
    let pool = db.sqlite_pool().unwrap().options();
    assert_eq!(pool.get_max_connections(), 3);
    assert_eq!(pool.get_acquire_timeout(), Duration::from_secs(2));

    let changed = options.connect_options(|connect| {
        connect.max_connections(5);
    });
    let db = Database::<MainDb>::connect(&changed).await.unwrap();
    assert_eq!(db.sqlite_pool().unwrap().options().get_max_connections(), 5);
}

/// OR-25: the pool of a database in a file does not ping at every acquire, unless `connect_options` says so.
#[tokio::test]
async fn the_ping_of_every_acquire_is_off() {
    let folder = Folder::new("ping");
    let options = OrmOptions::new(folder.url("db.sqlite"));
    let db = Database::<MainDb>::connect(&options).await.unwrap();
    assert!(
        !db.sqlite_pool()
            .unwrap()
            .options()
            .get_test_before_acquire()
    );

    let always = options.connect_options(|connect| {
        connect.test_before_acquire(true);
    });
    let db = Database::<MainDb>::connect(&always).await.unwrap();
    assert!(
        db.sqlite_pool()
            .unwrap()
            .options()
            .get_test_before_acquire()
    );
}

/// OR-7: a migration that fails runs once and stops the start.
#[tokio::test]
async fn a_failed_migration_is_not_repeated() {
    let runs = Arc::new(AtomicU32::new(0));
    let counted = runs.clone();
    let options = OrmOptions::new("sqlite::memory:")
        .retry_attempts(5)
        .migrations_run(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            async {
                Err(Exception::from(DbErr::Migration(
                    "no such column".to_owned(),
                )))
            }
        });
    let error = Database::<MainDb>::connect(&options).await.unwrap_err();
    assert!(error.to_string().contains("no such column"), "{error}");
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

/// A migration of SeaORM.
struct CreateNotes;

impl MigrationName for CreateNotes {
    /// Returns the name the migrator records.
    fn name(&self) -> &str {
        "m_create_notes"
    }
}

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for CreateNotes {
    /// Creates the table `notes`.
    async fn up(&self, manager: &SchemaManager) -> std::result::Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("CREATE TABLE notes (id INTEGER PRIMARY KEY)")
            .await?;
        Ok(())
    }
}

/// The migrations of the test.
struct Migrator;

#[sea_orm_migration::async_trait::async_trait]
impl MigratorTrait for Migrator {
    /// Returns the only migration.
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(CreateNotes)]
    }
}

/// Runs a statement that needs the table `notes`.
async fn notes_exist(connection: &DatabaseConnection) -> bool {
    connection
        .execute_unprepared("SELECT id FROM notes")
        .await
        .is_ok()
}

/// Both forms of section 3 of the spec: the migrations of SeaORM run at the start, and without the call nothing does.
#[tokio::test]
async fn migrations_of_sea_orm() {
    let options = OrmOptions::new("sqlite::memory:")
        .migrations_run(|db| async move { Ok(Migrator::up(&db, None).await?) });
    let db = Database::<MainDb>::connect(&options).await.unwrap();
    assert!(notes_exist(db.connection()).await);

    let without = Database::<MainDb>::connect(&OrmOptions::new("sqlite::memory:"))
        .await
        .unwrap();
    assert!(!notes_exist(without.connection()).await);
}

/// Whether the hook of the importing module found the pool open.
#[derive(Default)]
struct Seen(AtomicU32);

/// A provider that queries while it stops.
#[injectable]
impl LastQuery {
    pub(self) fn constructor(db: Database<MainDb>, seen: Seen);
}

impl OnApplicationShutdown for LastQuery {
    /// Queries the database, which must still be open.
    async fn on_application_shutdown(&self, _signal: Option<ShutdownSignal>) -> Result<()> {
        self.db.ping().await?;
        self.seen.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// What a running message waits for.
struct Gate {
    entered: Notify,
    open: Semaphore,
}

impl Default for Gate {
    /// Returns a closed gate.
    fn default() -> Self {
        Self {
            entered: Notify::new(),
            open: Semaphore::new(0),
        }
    }
}

/// Returns the number of users after the gate has opened.
#[injectable]
impl SlowController {
    pub(self) fn constructor(users: Users, gate: Gate);
}

#[controller]
impl SlowController {
    /// Waits for the gate, then queries.
    #[message_pattern("count")]
    pub async fn count(&self) -> Result<u64> {
        self.gate.entered.notify_one();
        let _permit = self.gate.open.acquire().await.map_err(Exception::from)?;
        self.users.count().await
    }
}

/// A module that imports the database and queries it while it stops.
#[module(
    imports = [OrmModule<MainDb>],
    providers = [LastQuery, { provide: Seen, use_value: Seen::default() }],
    exports = [Seen],
)]
struct ShutdownModule;

/// The application of the shutdown test.
#[module(
    imports = [OrmModule<MainDb>, ShutdownModule],
    controllers = [SlowController],
    providers = [Users, { provide: Gate, use_value: Gate::default() }],
)]
struct DrainModule;

/// OR-15: a message that still queries during shutdown gets its answer, the hooks of importing modules find the pool
/// open, and then it is closed.
#[tokio::test]
async fn the_pool_closes_after_the_drain() {
    let module = Test::create_testing_module::<DrainModule>()
        .compile()
        .await
        .unwrap();
    let db = module.get::<Database<MainDb>>().unwrap();
    let gate = module.get::<Gate>().unwrap();
    let seen = module.get::<Seen>().unwrap();
    let service = module.start_microservice().await.unwrap();
    let client = service.client::<()>();

    let call = tokio::spawn(async move { client.send::<u64>("count", ()).await });
    gate.entered.notified().await;
    let closing = tokio::spawn(service.close());
    tokio::task::yield_now().await;
    assert!(!db.sqlite_pool().unwrap().is_closed());
    gate.open.add_permits(1);

    assert_eq!(call.await.unwrap().unwrap(), 0);
    closing.await.unwrap().unwrap();
    assert_eq!(seen.0.load(Ordering::SeqCst), 1);
    assert!(db.sqlite_pool().unwrap().is_closed());
}

/// The hook of the database itself: it closes the pool it made, and leaves one it was given.
#[tokio::test]
async fn only_an_own_pool_is_closed() {
    let own = database().await;
    let given = database().await;
    let borrowed: Database<MainDb> = Database::from_connection(given.connection().clone());

    borrowed.on_application_shutdown(None).await.unwrap();
    assert!(!given.sqlite_pool().unwrap().is_closed());

    own.on_application_shutdown(None).await.unwrap();
    assert!(own.sqlite_pool().unwrap().is_closed());
    let error = own.ping().await.unwrap_err();
    assert!(error.downcast_ref::<DbErr>().is_some(), "{error:?}");
}

/// A marker for the database whose connection is never returned.
struct StuckDb;

/// OR-15: a connection that is never returned gives a warning after 5 seconds, and the shutdown goes on.
#[tokio::test]
async fn a_connection_that_is_not_returned() {
    capture_log();
    let db = Database::<StuckDb>::connect(&OrmOptions::new("sqlite::memory:"))
        .await
        .unwrap();
    let held = db.begin().await.unwrap();
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    db.on_application_shutdown(None).await.unwrap();
    assert!(started.elapsed() >= Duration::from_secs(5));
    let log = log();
    assert!(
        log.lines().any(|line| line.contains("WARN")
            && line.contains("the database `StuckDb` still has connections in use after 5s")),
        "{log}"
    );
    drop(held);
}

/// `Debug` of a database writes the name of its marker only, and of the options no URL.
#[test]
fn debug_has_no_url() {
    let options = OrmOptions::new("postgres://ada:s3cret@db.internal/shop");
    let text = format!("{options:?}");
    assert!(
        text.starts_with("OrmOptions { database: Some(\"PostgreSQL\")"),
        "{text}"
    );
    for secret in ["s3cret", "ada", "db.internal", "shop"] {
        assert!(!text.contains(secret), "{text}");
    }
}
