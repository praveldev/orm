//! Against a MySQL server. Every test is ignored: run with
//! `cargo test -p pravel-orm --features mysql --test mysql -- --ignored` and `MYSQL_URL`.

#![cfg(feature = "mysql")]
// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

#[cfg(feature = "migrations")]
#[path = "common/commands.rs"]
mod commands;
mod common;
#[cfg(feature = "migrations")]
#[path = "common/migrations.rs"]
mod migrations;
#[path = "common/server.rs"]
mod server;

use common::{item, product};
use pravel_orm::{Repository, sea_orm, sqlx};
use sea_orm::{ColumnTrait, Condition, Set};
use server::ServerDb;

/// The tables of the tests.
const SCHEMA: [&str; 2] = [
    "CREATE TABLE users (id BIGINT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(255) NOT NULL UNIQUE)",
    "CREATE TABLE accounts (id BIGINT AUTO_INCREMENT PRIMARY KEY, user_id BIGINT NOT NULL, \
     FOREIGN KEY (user_id) REFERENCES users (id))",
];

/// The table of the products.
const PRODUCTS: [&str; 2] = [
    "DROP TABLE IF EXISTS products",
    "CREATE TABLE products (id BIGINT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(255) NOT NULL UNIQUE, \
     stock BIGINT NOT NULL DEFAULT 0, grade INT NOT NULL DEFAULT 1, ratio DOUBLE)",
];

/// OR-52, OR-57 and OR-58: `upsert`, the aggregates, and the count of a row that has the value already.
#[tokio::test]
#[ignore = "needs MYSQL_URL"]
async fn upsert_aggregates_and_changed_rows() {
    let (_tables, db) = server::fresh("MYSQL_URL", &PRODUCTS).await;
    let products: Repository<product::Entity, ServerDb> = db.repository();
    let name = [product::Column::Name];
    let large = 1_i64 << 53;
    products
        .upsert([item("a", 1), item("b", 1)], name)
        .await
        .unwrap();
    products.upsert([item("a", large)], name).await.unwrap();
    let only_name = product::ActiveModel {
        name: Set("a".to_owned()),
        ..Default::default()
    };
    products.upsert([only_name], name).await.unwrap();
    assert_eq!(products.count().await.unwrap(), 2);

    let (stock, grade) = (product::Column::Stock, product::Column::Grade);
    let all = Condition::all;
    assert_eq!(
        products.sum::<i64>(stock, all()).await.unwrap(),
        Some(large + 1)
    );
    assert_eq!(products.sum::<f64>(grade, all()).await.unwrap(), Some(2.0));
    assert_eq!(products.average(grade, all()).await.unwrap(), Some(1.0));
    assert_eq!(
        products.minimum::<i64>(stock, all()).await.unwrap(),
        Some(1)
    );
    assert_eq!(
        products.maximum::<i32>(grade, all()).await.unwrap(),
        Some(1)
    );
    let ratio = product::Column::Ratio;
    assert_eq!(products.sum::<f64>(ratio, all()).await.unwrap(), None);

    let same = product::ActiveModel {
        grade: Set(1),
        ..Default::default()
    };
    let matched = products.update_by(stock.eq(1), same).await.unwrap();
    assert_eq!(matched, 1);
}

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

/// CO11 to CO13: the commands on MySQL, where the migrations before a failing one stay.
#[cfg(feature = "migrations")]
#[tokio::test]
#[ignore = "needs MYSQL_URL"]
async fn migration_commands() {
    let (_tables, _db) = server::fresh("MYSQL_URL", &commands::CLEAN).await;
    let (code, answer) = commands::command::<migrations::Broken>("migration:run").await;
    assert_eq!(code, 1);
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("ran and stays so: m1_first"), "{error}");

    let (code, answer) = commands::command::<migrations::Two>("migration:run").await;
    assert_eq!(
        (code, &answer["migrations"]),
        (0, &serde_json::json!(["m2_second"]))
    );
    let (code, answer) = commands::command::<migrations::Two>("migration:show").await;
    assert_eq!((code, &answer["pending"]), (0, &serde_json::json!(0)));
    let (code, answer) = commands::command::<migrations::Two>("migration:revert").await;
    assert_eq!(
        (code, &answer["migrations"]),
        (0, &serde_json::json!(["m2_second"]))
    );
}
