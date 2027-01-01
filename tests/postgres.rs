//! Against a PostgreSQL server. Every test is ignored: run with
//! `cargo test -p pravel-orm --features postgres --test postgres -- --ignored` and `DATABASE_URL`.

#![cfg(feature = "postgres")]
// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

#[cfg(feature = "migrations")]
#[path = "common/entities.rs"]
#[macro_use]
mod entities;
#[cfg(feature = "migrations")]
#[path = "common/commands.rs"]
mod commands;
mod common;
#[cfg(feature = "migrations")]
#[path = "common/migrations.rs"]
mod migrations;
#[cfg(feature = "migrations")]
#[path = "common/schema_commands.rs"]
mod schema_commands;
#[path = "common/server.rs"]
mod server;

use std::time::Duration;

use common::{capture_log, item, log, product};
use pravel::prelude::*;
use pravel_orm::{
    Database, LockMode, OrmError, OrmExceptionFilter, OrmModule, OrmOptions, Repository,
    prelude::FromQueryResult, sea_orm, sqlx,
};
use pravel_testing::{Test, request};
use sea_orm::{ColumnTrait, Condition, ConnectionTrait, DbErr, sea_query::ArrayType};
use serde_json::{Value, json};
use server::ServerDb;

/// The tables of the tests.
const SCHEMA: [&str; 2] = [
    "CREATE TABLE users (id BIGSERIAL PRIMARY KEY, name TEXT NOT NULL UNIQUE)",
    "CREATE TABLE accounts (id BIGSERIAL PRIMARY KEY, user_id BIGINT NOT NULL REFERENCES users (id))",
];

/// The table of the products.
const PRODUCTS: [&str; 2] = [
    "DROP TABLE IF EXISTS products",
    "CREATE TABLE products (id BIGSERIAL PRIMARY KEY, name TEXT NOT NULL UNIQUE, \
     stock BIGINT NOT NULL DEFAULT 0, grade INTEGER NOT NULL DEFAULT 1, ratio DOUBLE PRECISION)",
];

/// OR-59: of twenty calls at the same time on a stock of five, exactly five take one.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_decrement_never_takes_more_than_there_is() {
    let (_tables, db) = server::fresh("DATABASE_URL", &PRODUCTS).await;
    let products: Repository<product::Entity, ServerDb> = db.repository();
    products.insert(item("a", 5)).await.unwrap();
    let calls: Vec<_> = (0..20)
        .map(|_| {
            let products: Repository<product::Entity, ServerDb> = db.repository();
            tokio::spawn(async move {
                let stock = product::Column::Stock;
                products.decrement(stock.gte(1), stock, 1).await.unwrap()
            })
        })
        .collect();
    let mut taken = 0;
    for call in calls {
        taken += call.await.unwrap();
    }
    assert_eq!(taken, 5);
    assert_eq!(
        products
            .find_one_or_fail(Condition::all())
            .await
            .unwrap()
            .stock,
        0
    );
}

/// OR-60: a second lock of a row waits until the first transaction ends.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_second_lock_waits() {
    let (_tables, db) = server::fresh("DATABASE_URL", &PRODUCTS).await;
    let products: Repository<product::Entity, ServerDb> = db.repository();
    products.insert(item("a", 1)).await.unwrap();
    let holder = db.begin().await.unwrap();
    holder
        .repository::<product::Entity>()
        .find_one_by_with_lock(Condition::all(), LockMode::PessimisticWrite)
        .await
        .unwrap();
    let waiting = tokio::spawn({
        let db = db.clone();
        async move {
            db.transaction(async |tx| {
                tx.repository::<product::Entity>()
                    .find_one_by_with_lock(Condition::all(), LockMode::PessimisticWrite)
                    .await
            })
            .await
        }
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!waiting.is_finished());
    holder.commit().await.unwrap();
    assert!(waiting.await.unwrap().unwrap().is_some());
}

/// OR-52: the aggregates of `bigint`, `integer` and `double precision`, and an `i64` added to an `integer`.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn aggregates_of_the_types_of_the_server() {
    let (_tables, db) = server::fresh("DATABASE_URL", &PRODUCTS).await;
    let products: Repository<product::Entity, ServerDb> = db.repository();
    let (stock, grade, ratio) = (
        product::Column::Stock,
        product::Column::Grade,
        product::Column::Ratio,
    );
    let all = Condition::all;
    assert_eq!(products.sum::<i64>(stock, all()).await.unwrap(), None);
    let large = 1_i64 << 53;
    let mut first = item("a", large);
    first.ratio = sea_orm::Set(Some(0.5));
    let mut second = item("b", 1);
    second.ratio = sea_orm::Set(None);
    products.insert_many([first, second]).await.unwrap();
    assert_eq!(products.increment(all(), grade, 2_i64).await.unwrap(), 2);

    assert_eq!(
        products.sum::<i64>(stock, all()).await.unwrap(),
        Some(large + 1)
    );
    assert_eq!(products.sum::<i64>(grade, all()).await.unwrap(), Some(6));
    assert_eq!(products.sum::<f64>(ratio, all()).await.unwrap(), Some(0.5));
    assert_eq!(products.average(grade, all()).await.unwrap(), Some(3.0));
    assert_eq!(products.average(ratio, all()).await.unwrap(), Some(0.5));
    assert!(products.average(stock, all()).await.unwrap().is_some());
    assert_eq!(
        products.minimum::<i64>(stock, all()).await.unwrap(),
        Some(1)
    );
    assert_eq!(
        products.maximum::<i32>(grade, all()).await.unwrap(),
        Some(3)
    );
    assert_eq!(
        products.maximum::<f64>(ratio, all()).await.unwrap(),
        Some(0.5)
    );
}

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

/// Empties the table of the users, so that the keys start at 1 again.
async fn empty(db: &Database<ServerDb>) {
    db.execute("TRUNCATE users RESTART IDENTITY CASCADE", [])
        .await
        .unwrap();
}

/// Runs `$body` with `$on` as the database `$db`, and again with `$on` as a transaction on it, each time with an
/// empty table. A statement that the server refuses ends a transaction, so it is not tested in here.
macro_rules! on_each {
    ($db:ident, |$on:ident| $body:block) => {{
        {
            empty(&$db).await;
            let $on: &Database<ServerDb> = &$db;
            $body
        }
        {
            empty(&$db).await;
            let tx = $db.begin().await.unwrap();
            {
                let $on = &tx;
                $body
            }
            tx.commit().await.unwrap();
        }
    }};
}

/// A row read by name, with the fields in another order than the columns of the table.
#[derive(Debug, PartialEq, FromQueryResult)]
struct Reversed {
    name: String,
    id: i64,
}

/// OR-29 and OR-30: columns fill fields by name, also into the model of an entity, and no rows are an empty list.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_rows_by_name() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    on_each!(db, |on| {
        let none: Vec<Reversed> = on.query("SELECT id, name FROM users", []).await.unwrap();
        assert!(none.is_empty());
        on.execute("INSERT INTO users (name) VALUES ($1)", ["Ada".into()])
            .await
            .unwrap();
        let rows: Vec<Reversed> = on
            .query("SELECT id, name, 7 AS too_many FROM users", [])
            .await
            .unwrap();
        assert_eq!(
            rows,
            [Reversed {
                name: "Ada".to_owned(),
                id: 1
            }]
        );
        let models = on
            .query::<common::user::Model>("SELECT * FROM users", [])
            .await
            .unwrap();
        assert_eq!(
            models,
            [common::user::Model {
                id: 1,
                name: "Ada".to_owned()
            }]
        );
    });
}

/// OR-32 and OR-33: columns are read by position, too few are an error, and `NULL` needs an `Option`.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_rows_by_position() {
    type Twelve = (i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32);
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    on_each!(db, |on| {
        let three: Vec<(i64, String, bool)> = on
            .query_tuples("SELECT 1::int8, 'Ada'::text, true, 4", [])
            .await
            .unwrap();
        assert_eq!(three, [(1, "Ada".to_owned(), true)]);
        let single: Option<i64> = on.query_one_tuple("SELECT 5::int8", []).await.unwrap();
        assert_eq!(single, Some(5));
        let wrapped: Vec<(i64,)> = on.query_tuples("SELECT 5::int8", []).await.unwrap();
        assert_eq!(wrapped, [(5,)]);
        let twelve: Option<Twelve> = on
            .query_one_tuple("SELECT 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12", [])
            .await
            .unwrap();
        assert_eq!(twelve, Some((1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12)));
        assert!(
            on.query_tuples::<(i64, i64)>("SELECT 1::int8", [])
                .await
                .is_err()
        );
        assert!(
            on.query_one_tuple::<(i64, Option<i64>)>("SELECT 1::int8", [])
                .await
                .is_err()
        );
        let error = on
            .query_one_tuple::<String>("SELECT NULL::text", [])
            .await
            .unwrap_err();
        assert!(
            matches!(error.downcast_ref::<DbErr>(), Some(DbErr::Type(_))),
            "{error:?}"
        );
        let value: Option<Option<String>> =
            on.query_one_tuple("SELECT NULL::text", []).await.unwrap();
        assert_eq!(value, Some(None));
    });
}

/// OR-34: a count is an `i64`, a `u64` fails when it is read, and `EXISTS` is a `bool`.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_types_of_counts() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    on_each!(db, |on| {
        let count: Option<i64> = on
            .query_one_tuple("SELECT count(*) FROM users", [])
            .await
            .unwrap();
        assert_eq!(count, Some(0));
        assert!(
            on.query_one_tuple::<u64>("SELECT count(*) FROM users", [])
                .await
                .is_err()
        );
        let exists: Option<bool> = on
            .query_one_tuple("SELECT EXISTS(SELECT 1 FROM users)", [])
            .await
            .unwrap();
        assert_eq!(exists, Some(false));
    });
}

/// OR-35: no row is `None`, further rows are no error, and the database works afterwards.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_first_row() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    on_each!(db, |on| {
        let sql = "SELECT name FROM users ORDER BY name";
        assert_eq!(on.query_one_tuple::<String>(sql, []).await.unwrap(), None);
        for name in ["Bob", "Ada"] {
            on.execute("INSERT INTO users (name) VALUES ($1)", [name.into()])
                .await
                .unwrap();
        }
        assert_eq!(
            on.query_one_tuple::<String>(sql, []).await.unwrap(),
            Some("Ada".to_owned())
        );
        let all: Vec<String> = on.query_tuples(sql, []).await.unwrap();
        assert_eq!(all, ["Ada", "Bob"]);
    });
}

/// One column for each type of parameter.
type Mixed = (String, i32, bool, Vec<u8>, Option<String>);

/// OR-36: every parameter is bound, and PostgreSQL refuses a wrong number of them.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_parameters() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    on_each!(db, |on| {
        let hostile = "'); DROP TABLE users; --";
        on.execute("INSERT INTO users (name) VALUES ($1)", [hostile.into()])
            .await
            .unwrap();
        let stored: Option<String> = on
            .query_one_tuple("SELECT name FROM users", [])
            .await
            .unwrap();
        assert_eq!(stored.as_deref(), Some(hostile));
        let row: Option<Mixed> = on
            .query_one_tuple(
                "SELECT $1::text, $2::int4, $3::bool, $4::bytea, $5::text",
                [
                    "Ada".into(),
                    3.into(),
                    true.into(),
                    vec![0_u8, 1, 255].into(),
                    None::<String>.into(),
                ],
            )
            .await
            .unwrap();
        assert_eq!(
            row,
            Some(("Ada".to_owned(), 3, true, vec![0, 1, 255], None))
        );
        let made: Vec<sea_orm::Value> = (1..=3).map(Into::into).collect();
        let sum: Option<i32> = on
            .query_one_tuple("SELECT $1::int4 + $2::int4 + $3::int4", made)
            .await
            .unwrap();
        assert_eq!(sum, Some(6));
    });
    let sql = "SELECT $1::int4, $2::int4";
    assert!(
        db.query_tuples::<(i32, i32)>(sql, [1.into()])
            .await
            .is_err()
    );
    let tx = db.begin().await.unwrap();
    assert!(
        tx.query_tuples::<(i32, i32)>(sql, [1.into()])
            .await
            .is_err()
    );
}

/// OR-37: `execute` counts the changed rows, and `RETURNING` works with the `query` methods.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_changed_rows_and_returning() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    on_each!(db, |on| {
        let inserted = on
            .execute("INSERT INTO users (name) VALUES ('Ada'), ('Bob')", [])
            .await
            .unwrap();
        assert_eq!(inserted, 2);
        let update = "UPDATE users SET name = name || '!' WHERE name = $1";
        assert_eq!(on.execute(update, ["Bob".into()]).await.unwrap(), 1);
        assert_eq!(on.execute(update, ["Eve".into()]).await.unwrap(), 0);
        let skipped = on
            .execute(
                "INSERT INTO users (name) VALUES ('Ada') ON CONFLICT DO NOTHING",
                [],
            )
            .await
            .unwrap();
        assert_eq!(skipped, 0);

        // Two rows change and one is read: the other one is changed too.
        let first: Option<Reversed> = on
            .query_one("UPDATE users SET name = name || '?' RETURNING id, name", [])
            .await
            .unwrap();
        assert!(first.is_some());
        let names: Vec<String> = on
            .query_tuples("SELECT name FROM users ORDER BY id", [])
            .await
            .unwrap();
        assert_eq!(names, ["Ada?", "Bob!?"]);
        let deleted = on.execute("DELETE FROM users", []).await.unwrap();
        assert_eq!(deleted, 2);
    });
}

/// OR-40: a transaction sees its own changes, and they are gone after an error.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_in_a_transaction() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    let failed = db
        .transaction(async |tx| {
            tx.execute("INSERT INTO users (name) VALUES ($1)", ["Ada".into()])
                .await?;
            let seen: Vec<String> = tx.query_tuples("SELECT name FROM users", []).await?;
            assert_eq!(seen, ["Ada"]);
            Err::<(), _>(NotFoundException::new("undo").into())
        })
        .await;
    assert!(failed.is_err());
    let left: Vec<String> = db.query_tuples("SELECT name FROM users", []).await.unwrap();
    assert!(left.is_empty());
}

/// The statement that takes the name `Ada`.
const TAKE: &str = "INSERT INTO users (name) VALUES ('Ada')";

/// The same statement with `RETURNING`.
const TAKE_RETURNING: &str = "INSERT INTO users (name) VALUES ('Ada') RETURNING id";

/// Routes that take a name twice with plain SQL.
#[controller("taken")]
impl TakenController {
    /// Takes the database.
    fn constructor(db: Database<ServerDb>);

    /// With `execute`.
    #[get("execute")]
    pub async fn execute() -> Result<()> {
        self.db.execute(TAKE, []).await?;
        self.db.execute(TAKE, []).await?;
        Ok(())
    }

    /// With `RETURNING`.
    #[get("returning")]
    pub async fn returning() -> Result<()> {
        self.db.query_one_tuple::<i64>(TAKE_RETURNING, []).await?;
        self.db.query_one_tuple::<i64>(TAKE_RETURNING, []).await?;
        Ok(())
    }

    /// With `execute` in a transaction.
    #[get("tx-execute")]
    pub async fn execute_in_transaction() -> Result<()> {
        self.db
            .transaction(async |tx| {
                tx.execute(TAKE, []).await?;
                tx.execute(TAKE, []).await?;
                Ok(())
            })
            .await
    }

    /// With `RETURNING` in a transaction.
    #[get("tx-returning")]
    pub async fn returning_in_transaction() -> Result<()> {
        self.db
            .transaction(async |tx| {
                tx.query_one_tuple::<i64>(TAKE_RETURNING, []).await?;
                tx.query_one_tuple::<i64>(TAKE_RETURNING, []).await?;
                Ok(())
            })
            .await
    }
}

/// The application of the taken names.
#[module(
    imports = [OrmModule<ServerDb>],
    controllers = [TakenController],
    providers = [{ provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct TakenModule;

/// OR-38: a taken key is 409, with `execute` and with `RETURNING`.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_taken_key_is_a_conflict() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    let module = Test::create_testing_module::<TakenModule>()
        .compile()
        .await
        .unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    for path in ["execute", "returning", "tx-execute", "tx-returning"] {
        empty(&db).await;
        let response = request(&app)
            .get(&format!("/taken/{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status, StatusCode::CONFLICT, "{path}");
        assert_eq!(
            response.json::<Value>().unwrap(),
            json!({ "statusCode": 409, "message": "Already exists" }),
            "{path}"
        );
    }
}

/// Routes that run into errors of the server and of the parameters.
#[controller("values")]
impl ValuesController {
    /// Takes the database.
    fn constructor(db: Database<ServerDb>);

    /// Casts a text to a number. The message of the server quotes the text.
    #[get("cast")]
    pub async fn cast() -> Result<()> {
        self.db
            .query_one_tuple::<i32>("SELECT $1::text::int4", ["marker-5d21".into()])
            .await?;
        Ok(())
    }

    /// Binds a number of the client.
    #[get(":id")]
    pub async fn show(id: u64) -> Result<String> {
        let found: Option<i64> = self
            .db
            .query_one_tuple("SELECT $1::int8", [id.into()])
            .await?;
        Ok(format!("{found:?}"))
    }
}

/// The application of the values.
#[module(
    imports = [OrmModule<ServerDb>],
    controllers = [ValuesController],
    providers = [{ provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct ValuesModule;

/// The filter logs no value of a message of the server that quotes one, nor a number that does not fit.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_values_are_not_logged() {
    capture_log();
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    let error = db
        .query_one_tuple::<i32>("SELECT $1::text::int4", ["marker-5d21".into()])
        .await
        .unwrap_err();
    // The case is real: the text of the error has the value.
    assert!(error.to_string().contains("marker-5d21"), "{error}");

    let module = Test::create_testing_module::<ValuesModule>()
        .compile()
        .await
        .unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    for path in ["/values/cast", "/values/18446744073709551615"] {
        let response = request(&app).get(path).send().await.unwrap();
        assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR, "{path}");
        assert_eq!(
            response.json::<Value>().unwrap(),
            json!({ "statusCode": 500, "message": "Internal server error" }),
            "{path}"
        );
    }
    assert!(log().contains("code 22P02"), "{}", log());
    assert!(
        log().contains("Error converting `u64` into `i64`"),
        "{}",
        log()
    );
    assert!(!log().contains("marker-5d21"), "{}", log());
    assert!(!log().contains("18446744073709551615"), "{}", log());
}

/// A `u64` that does not fit is an error and one that does is bound; an array is bound, and a wrong one is an error
/// and no panic.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn sql_numbers_and_arrays() {
    let (_tables, db) = server::fresh("DATABASE_URL", &SCHEMA).await;
    on_each!(db, |on| {
        let fits = i64::MAX.unsigned_abs();
        let bound: Option<i64> = on
            .query_one_tuple("SELECT $1::int8", [fits.into()])
            .await
            .unwrap();
        assert_eq!(bound, Some(i64::MAX));
        on.execute(
            "INSERT INTO users (name) SELECT unnest($1::text[])",
            [vec!["Ada".to_owned(), "Bob".to_owned()].into()],
        )
        .await
        .unwrap();
        let found: Vec<String> = on
            .query_tuples(
                "SELECT name FROM users WHERE id = ANY($1) ORDER BY id",
                [vec![1_u64, 2].into()],
            )
            .await
            .unwrap();
        assert_eq!(found, ["Ada", "Bob"]);
        let empty: Option<bool> = on
            .query_one_tuple("SELECT 1 = ANY($1)", [Vec::<i32>::new().into()])
            .await
            .unwrap();
        assert_eq!(empty, Some(false));

        let wrong: [sea_orm::Value; 5] = [
            u64::MAX.into(),
            vec![u64::MAX].into(),
            sea_orm::Value::Array(ArrayType::Int, Some(Box::new(vec!["x".into()]))),
            sea_orm::Value::Array(ArrayType::Int, Some(Box::new(vec![None::<i32>.into()]))),
            sea_orm::Value::Array(ArrayType::TinyUnsigned, None),
        ];
        for value in wrong {
            assert!(on.execute("SELECT $1", [value]).await.is_err());
        }
    });
}

/// Versions of one table, for `synchronize`.
macro_rules! version {
    ($name:ident, $(#[$attribute:meta])*) => {
        /// One version of the table.
        mod $name {
            use pravel_orm::prelude::*;

            /// One person.
            #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
            #[sea_orm(table_name = "sync_people")]
            pub struct Model {
                /// The key.
                #[sea_orm(primary_key)]
                pub id: i64,
                /// The name.
                $(#[$attribute])*
                pub name: String,
            }

            /// No relations are declared.
            #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
            pub enum Relation {}

            impl ActiveModelBehavior for ActiveModel {}
        }
    };
}

version!(plain,);
version!(unique, #[sea_orm(unique)]);
version!(grouped, #[sea_orm(unique_key = "name")]);

/// `synchronize` removes a unique key, whether it is a constraint, the index of a `unique_key` or the index that it
/// added for `unique` itself.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn synchronize_removes_unique_keys() {
    let (_tables, db) = server::fresh("DATABASE_URL", &["DROP TABLE IF EXISTS sync_people"]).await;
    let start = async |register: fn(pravel_orm::Entities) -> pravel_orm::Entities| {
        let options = OrmOptions::new(server::url())
            .retry_attempts(1)
            .synchronize(register);
        Database::<ServerDb>::connect(&options).await.map(drop)
    };
    let insert = "INSERT INTO sync_people (name) VALUES ('Ada')";
    for (first, second) in [
        // A constraint that was made with the table.
        (
            (|s| s.register(unique::Entity)) as fn(pravel_orm::Entities) -> _,
            None,
        ),
        // The index of a group.
        (|s| s.register(grouped::Entity), None),
        // The index that `synchronize` adds to a column that exists.
        (
            |s| s.register(plain::Entity),
            Some((|s| s.register(unique::Entity)) as fn(pravel_orm::Entities) -> _),
        ),
    ] {
        db.connection()
            .execute_unprepared("DROP TABLE IF EXISTS sync_people")
            .await
            .unwrap();
        start(first).await.unwrap();
        if let Some(second) = second {
            start(second).await.unwrap();
        }
        // The key is there before it is removed.
        db.connection().execute_unprepared(insert).await.unwrap();
        assert!(db.connection().execute_unprepared(insert).await.is_err());
        db.connection()
            .execute_unprepared("DELETE FROM sync_people")
            .await
            .unwrap();
        for _ in 0..2 {
            start(|s| s.register(plain::Entity)).await.unwrap();
        }
        for _ in 0..2 {
            db.connection().execute_unprepared(insert).await.unwrap();
        }
    }
}

/// A key that `synchronize` drops as a constraint does not take an index of the same name in another schema of the
/// search path with it.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn synchronize_leaves_other_schemas_alone() {
    let (_tables, db) = server::fresh(
        "DATABASE_URL",
        &[
            "DROP TABLE IF EXISTS sync_people",
            "DROP SCHEMA IF EXISTS sync_other CASCADE",
            "CREATE SCHEMA sync_other",
            "CREATE TABLE sync_other.people (name TEXT)",
            "CREATE UNIQUE INDEX sync_people_name_key ON sync_other.people (name)",
        ],
    )
    .await;
    let start = async |register: fn(pravel_orm::Entities) -> pravel_orm::Entities| {
        let options = OrmOptions::new(server::url())
            .retry_attempts(1)
            .connect_options(|options| {
                options.set_schema_search_path("public,sync_other");
            })
            .synchronize(register);
        Database::<ServerDb>::connect(&options).await.map(drop)
    };
    start(|s| s.register(unique::Entity)).await.unwrap();
    for _ in 0..2 {
        start(|s| s.register(plain::Entity)).await.unwrap();
    }
    let others: i64 = db
        .query_one_tuple(
            "SELECT count(*) FROM pg_indexes WHERE schemaname = 'sync_other'",
            [],
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(others, 1);
}

/// CO11: of two `migration:run` at the same time, each names what it ran itself.
#[cfg(feature = "migrations")]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn two_migration_runs_at_the_same_time() {
    let (_tables, _db) = server::fresh("DATABASE_URL", &commands::CLEAN).await;
    let run = || commands::command::<migrations::Slow>("migration:run");
    let ((first, mut one), (second, mut other)) = tokio::join!(run(), run());
    assert_eq!((first, second), (0, 0), "{one} {other}");
    if one["migrations"] == serde_json::json!([]) {
        std::mem::swap(&mut one, &mut other);
    }
    assert_eq!(
        one["migrations"],
        serde_json::json!(["m1_first", "m5_slow"])
    );
    assert_eq!(other["migrations"], serde_json::json!([]));
}

/// CO11 and CO12: PostgreSQL has a run in one transaction, so that a failing migration leaves nothing.
#[cfg(feature = "migrations")]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_failing_migration_leaves_nothing() {
    let (_tables, _db) = server::fresh("DATABASE_URL", &commands::CLEAN).await;
    let (code, answer) = commands::command::<migrations::Broken>("migration:run").await;
    assert_eq!(code, 1);
    let error = answer["error"].as_str().unwrap();
    assert!(error.ends_with("nothing was changed"), "{error}");
    let (code, answer) = commands::command::<migrations::Broken>("migration:show").await;
    assert_eq!(
        (code, &answer["pending"]),
        (1, &serde_json::json!(2)),
        "{answer}"
    );

    let (code, answer) = commands::command::<migrations::Two>("migration:run").await;
    assert_eq!(code, 0, "{answer}");
    let (code, answer) = commands::command::<migrations::Two>("migration:revert").await;
    assert_eq!(
        (code, &answer["migrations"]),
        (0, &serde_json::json!(["m2_second"]))
    );
}

/// The commands of the schema on a server.
#[cfg(feature = "migrations")]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn the_tables_of_the_entities() {
    let clean = [
        "DROP TABLE IF EXISTS cli_books",
        "DROP TABLE IF EXISTS \"cli_authors {x}\"",
        "DROP TABLE IF EXISTS cli_every",
        "DROP TYPE IF EXISTS cli_mood",
    ];
    let (_tables, db) = server::fresh("DATABASE_URL", &clean).await;
    schema_commands::the_tables_of_the_entities(db.connection()).await;
}

/// CO23 on a server: in a schema of its own, so that nothing else of the database is touched.
#[cfg(feature = "migrations")]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn drop_deletes_the_tables_of_the_schema() {
    let setup = [
        "DROP SCHEMA IF EXISTS cli_drop CASCADE",
        "CREATE SCHEMA cli_drop",
        "CREATE TYPE cli_drop.colour AS ENUM ('red')",
        "CREATE TABLE cli_drop.a (id int PRIMARY KEY, c cli_drop.colour)",
        "CREATE TABLE cli_drop.b (a int REFERENCES cli_drop.a (id))",
    ];
    let (_tables, _db) = server::fresh("DATABASE_URL", &setup).await;
    schema_commands::drop_in_schema("cli_drop").await;
}

/// The tables of the tests of the foreign keys and long names, dropped.
#[cfg(feature = "migrations")]
const KEYS: [&str; 4] = [
    "DROP TABLE IF EXISTS k_orders",
    "DROP TABLE IF EXISTS k_long_names_of_a_table",
    "DROP TABLE IF EXISTS k_users",
    "DROP TABLE IF EXISTS k_customers",
];

/// `migration:generate` writes no key under a name that another key has.
#[cfg(feature = "migrations")]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_key_under_a_taken_name() {
    let (_tables, db) = server::fresh("DATABASE_URL", &KEYS).await;
    schema_commands::a_key_under_a_taken_name(db.connection()).await;
}

/// A renamed column that a key refers to does not add the key again.
#[cfg(feature = "migrations")]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_renamed_referenced_column() {
    let (_tables, db) = server::fresh("DATABASE_URL", &KEYS).await;
    schema_commands::a_renamed_referenced_column(db.connection()).await;
}

/// Names longer than 63 bytes are not created again.
#[cfg(feature = "migrations")]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn names_that_postgres_cuts() {
    let (_tables, db) = server::fresh("DATABASE_URL", &KEYS).await;
    schema_commands::names_that_are_cut(db.connection()).await;
}

/// Entities whose columns have the settings of `#[column]`.
#[cfg(feature = "migrations")]
mod settings {
    use pravel_orm::prelude::*;

    /// One row.
    #[entity("column_settings")]
    pub struct Setting {
        #[primary_key]
        pub id: i64,
        #[column(type = "varchar(40)")]
        pub name: String,
        #[column(type = "char(3)", default = "EUR")]
        pub currency: String,
        #[column(type = "text", default = "")]
        pub notes: String,
        #[column(type = "decimal(16, 4)", default = -1.5)]
        pub price: Decimal,
        #[column(type = "jsonb")]
        pub details: Option<Json>,
        #[column(default = now())]
        pub created_at: ChronoDateTimeUtc,
        #[column(default = CURRENT_TIMESTAMP)]
        pub changed_at: ChronoDateTimeUtc,
        #[column(default = sql("now() + interval '1 day'"))]
        pub expires_at: ChronoDateTimeUtc,
    }
}

/// CL1: `synchronize` makes the columns that `#[column]` describes, and a second start changes nothing.
#[cfg(feature = "migrations")]
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn column_settings_reach_the_server() {
    use sea_orm::{ActiveModelTrait, Set};
    use settings::setting;

    let (_tables, db) =
        server::fresh("DATABASE_URL", &["DROP TABLE IF EXISTS column_settings"]).await;
    let options = OrmOptions::new(server::url())
        .retry_attempts(1)
        .synchronize(|schema| schema.register(setting::Entity));
    for _ in 0..2 {
        Database::<ServerDb>::connect(&options).await.unwrap();
    }
    let columns: Vec<(String, String, Option<i32>, Option<String>)> = db
        .query_tuples(
            "SELECT column_name::text, data_type::text, character_maximum_length::int, column_default::text \
             FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'column_settings' \
             ORDER BY ordinal_position",
            [],
        )
        .await
        .unwrap();
    let time = "timestamp with time zone";
    let expected = [
        ("name", "character varying", Some(40), None),
        ("currency", "character", Some(3), Some("'EUR'::bpchar")),
        ("notes", "text", None, Some("''::text")),
        ("price", "numeric", None, Some("'-1.5'::numeric")),
        ("details", "jsonb", None, None),
        ("created_at", time, None, Some("now()")),
        ("changed_at", time, None, Some("CURRENT_TIMESTAMP")),
        (
            "expires_at",
            time,
            None,
            Some("(now() + '1 day'::interval)"),
        ),
    ];
    let found: Vec<_> = columns
        .iter()
        .skip(1)
        .map(|(name, kind, length, default)| {
            (name.as_str(), kind.as_str(), *length, default.as_deref())
        })
        .collect();
    assert_eq!(found, expected);
    let digits: (i32, i32) = db
        .query_one_tuple(
            "SELECT numeric_precision::int, numeric_scale::int FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'column_settings' AND column_name = 'price'",
            [],
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(digits, (16, 4));

    let row = |name: String| setting::ActiveModel {
        name: Set(name),
        ..Default::default()
    };
    let first = row("a".to_owned()).insert(db.connection()).await.unwrap();
    let second = row("b".to_owned()).insert(db.connection()).await.unwrap();
    assert!(first.created_at < second.created_at);
    assert!(row("x".repeat(41)).insert(db.connection()).await.is_err());
}
