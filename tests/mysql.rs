//! Against a MySQL server. Every test is ignored: run with
//! `cargo test -p pravel-orm --features mysql --test mysql -- --ignored` and `MYSQL_URL`.

#![cfg(feature = "mysql")]
// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;

use pravel_orm::sqlx;

/// The tables of the tests.
const SCHEMA: [&str; 2] = [
    "CREATE TABLE users (id BIGINT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(255) NOT NULL UNIQUE)",
    "CREATE TABLE accounts (id BIGINT AUTO_INCREMENT PRIMARY KEY, user_id BIGINT NOT NULL, \
     FOREIGN KEY (user_id) REFERENCES users (id))",
];

/// Every method of a repository.
#[tokio::test]
#[ignore = "needs MYSQL_URL"]
async fn repository_methods() {
    let (_tables, db) = server::fresh("MYSQL_URL", &SCHEMA).await;
    server::repository_methods(db).await;
}

/// OR-10 and OR-11.
#[tokio::test]
#[ignore = "needs MYSQL_URL"]
async fn transactions() {
    let (_tables, db) = server::fresh("MYSQL_URL", &SCHEMA).await;
    server::transactions(db).await;
}

/// OR-16 to OR-18.
#[tokio::test]
#[ignore = "needs MYSQL_URL"]
async fn answers() {
    let (_tables, _db) = server::fresh("MYSQL_URL", &SCHEMA).await;
    server::answers().await;
}

/// OR-11: the client leaves while a row is locked; no transaction stays open.
#[tokio::test]
#[ignore = "needs MYSQL_URL"]
async fn no_transaction_stays_open() {
    let (_tables, db) = server::fresh("MYSQL_URL", &SCHEMA).await;
    server::leave_while_a_row_is_locked(db.clone()).await;
    let open: i64 = sqlx::query_scalar(
        "SELECT CAST(count(*) AS SIGNED) FROM information_schema.innodb_trx t \
         JOIN information_schema.processlist p ON p.id = t.trx_mysql_thread_id WHERE p.db = DATABASE()",
    )
    .fetch_one(db.mysql_pool().unwrap())
    .await
    .unwrap();
    assert_eq!(open, 0);
}

/// OR-23: a wrong password is not logged.
#[tokio::test]
#[ignore = "needs MYSQL_URL"]
async fn a_wrong_password() {
    let (_tables, _db) = server::fresh("MYSQL_URL", &SCHEMA).await;
    server::a_wrong_password().await;
}
