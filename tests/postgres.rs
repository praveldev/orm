//! Against a PostgreSQL server. Every test is ignored: run with
//! `cargo test -p pravel-orm --features postgres --test postgres -- --ignored` and `DATABASE_URL`.

#![cfg(feature = "postgres")]
// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;

use std::time::Duration;

use common::{capture_log, log};
use pravel::prelude::*;
use pravel_orm::{Database, OrmError, OrmExceptionFilter, OrmModule, OrmOptions, sea_orm, sqlx};
use pravel_testing::{Test, request};
use sea_orm::ConnectionTrait;
use server::ServerDb;

/// The tables of the tests.
const SCHEMA: [&str; 2] = [
    "CREATE TABLE users (id BIGSERIAL PRIMARY KEY, name TEXT NOT NULL UNIQUE)",
    "CREATE TABLE accounts (id BIGSERIAL PRIMARY KEY, user_id BIGINT NOT NULL REFERENCES users (id))",
];

/// Every method of a repository.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn repository_methods() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    server::repository_methods(db).await;
}

/// OR-10 and OR-11.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn transactions() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    server::transactions(db).await;
}

/// OR-16 to OR-18.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn answers() {
    let (_tables, _db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    server::answers().await;
}

/// OR-11: the client leaves while a row is locked; no transaction stays open.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn no_transaction_stays_open() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    server::leave_while_a_row_is_locked(db.clone()).await;
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity \
         WHERE datname = current_database() AND state LIKE 'idle in transaction%'",
    )
    .fetch_one(db.postgres_pool().unwrap())
    .await
    .unwrap();
    assert_eq!(open, 0);
}

/// OR-10: when the rollback fails too, the error of `work` is the one returned, and the failure is logged.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_failed_rollback_keeps_the_first_error() {
    capture_log();
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    let error = db
        .transaction(async |tx| {
            // The connection ends itself, so that the rollback has nowhere to go.
            let _ = tx
                .connection()
                .execute_unprepared("SELECT pg_terminate_backend(pg_backend_pid())")
                .await;
            Err::<(), _>(NotFoundException::new("the first error").into())
        })
        .await
        .unwrap_err();
    assert!(error.to_string().contains("the first error"), "{error}");
    assert!(
        log().contains("the rollback failed after an error"),
        "{}",
        log()
    );
}

/// A route that sleeps in the database.
#[injectable]
impl SleepController {
    pub(self) fn constructor(db: Database<ServerDb>);
}

#[controller("sleep")]
impl SleepController {
    /// Sleeps for longer than the test lasts.
    #[get]
    pub async fn sleep() -> Result<()> {
        self.db
            .connection()
            .execute_unprepared("SELECT pg_sleep(30) /* pravel-orm */")
            .await?;
        Ok(())
    }
}

/// The application of the test of a lost connection.
#[module(
    imports = [OrmModule<ServerDb>],
    controllers = [SleepController],
    providers = [{ provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct SleepModule;

/// OR-19: a connection that the server ends during a query is 503.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_terminated_connection_is_unavailable() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    let module = Test::create_testing_module::<SleepModule>()
        .compile()
        .await
        .unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    let agent = request(&app);
    let call = tokio::spawn(async move { agent.get("/sleep").send().await.unwrap() });
    let mut terminated = 0;
    while terminated == 0 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        terminated = sqlx::query(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
             WHERE query LIKE 'SELECT pg_sleep(30)%' AND pid <> pg_backend_pid()",
        )
        .execute(db.postgres_pool().unwrap())
        .await
        .unwrap()
        .rows_affected();
    }
    assert_eq!(call.await.unwrap().status, StatusCode::SERVICE_UNAVAILABLE);
}

/// Makes a pool of one connection, lets `idle` pass after the server has ended that connection, and returns the
/// database with the process of the ended connection.
async fn with_a_terminated_connection(
    other: &Database<ServerDb>,
    idle: Duration,
) -> (Database<ServerDb>, i32) {
    let options = OrmOptions::new(server::url())
        .retry_attempts(1)
        .max_connections(1);
    let db = Database::<ServerDb>::connect(&options).await.unwrap();
    let pid = backend(&db).await;
    // The connection goes back to the pool in a task, which pings it: end it only after that.
    while db.postgres_pool().unwrap().num_idle() == 0 {
        tokio::task::yield_now().await;
    }
    let ended: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1, 5000)")
        .bind(pid)
        .fetch_one(other.postgres_pool().unwrap())
        .await
        .unwrap();
    assert!(ended);
    tokio::time::sleep(idle).await;
    (db, pid)
}

/// Returns the server process of the connection that a query of `db` gets.
async fn backend(db: &Database<ServerDb>) -> i32 {
    sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(db.postgres_pool().unwrap())
        .await
        .unwrap()
}

/// OR-25: a connection that the server closed while it was idle for longer than the threshold is replaced, and no
/// query sees an error.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_closed_idle_connection_is_replaced() {
    let (_tables, other) = server::fresh("DATABASE_URL", &SCHEMA).await;
    let (db, ended) = with_a_terminated_connection(&other, Duration::from_millis(1100)).await;
    db.connection()
        .execute_unprepared("SELECT 1")
        .await
        .unwrap();
    assert_ne!(backend(&db).await, ended);
}

/// OR-25: a connection closed less than the threshold after its last use is not pinged, so its next query fails.
/// The pool then drops it, and the query after that works.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_closed_hot_connection_fails_one_query() {
    let (_tables, other) = server::fresh("DATABASE_URL", &SCHEMA).await;
    let started = std::time::Instant::now();
    let (db, ended) = with_a_terminated_connection(&other, Duration::ZERO).await;
    let first = db.connection().execute_unprepared("SELECT 1").await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "too slow to tell: the connection was no longer hot"
    );
    let error = first.unwrap_err();
    println!("the first query on a closed hot connection: {error:?}");
    db.connection()
        .execute_unprepared("SELECT 1")
        .await
        .unwrap();
    assert_ne!(backend(&db).await, ended);
}

/// OR-24: `sslmode=require` with the feature connects encrypted or does not connect at all.
#[cfg(feature = "tls")]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn tls_is_used_when_the_url_demands_it() {
    let (_tables, _db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    let url = server::url();
    let join = if url.contains('?') { '&' } else { '?' };
    let options = OrmOptions::new(format!("{url}{join}sslmode=require")).retry_attempts(1);
    match Database::<ServerDb>::connect(&options).await {
        Ok(db) => {
            let encrypted: bool =
                sqlx::query_scalar("SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()")
                    .fetch_one(db.postgres_pool().unwrap())
                    .await
                    .unwrap();
            assert!(encrypted);
        }
        Err(error) => assert!(
            matches!(error.downcast_ref::<OrmError>(), Some(OrmError::Connect(_))),
            "{error}"
        ),
    }
}

/// OR-24: without the feature, a URL that demands TLS fails at the start.
#[cfg(not(feature = "tls"))]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn tls_is_refused_without_its_feature() {
    let (_tables, _db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    let url = server::url();
    let join = if url.contains('?') { '&' } else { '?' };
    let options = OrmOptions::new(format!("{url}{join}sslmode=require"));
    let error = Database::<ServerDb>::connect(&options).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<OrmError>(),
        Some(&OrmError::MissingFeature("tls"))
    );
}

/// OR-23: a wrong password is not logged.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_wrong_password() {
    let (_tables, _db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    server::a_wrong_password().await;
}
