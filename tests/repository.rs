//! Each method of `Repository`, with a hit, a miss and an empty table, and the pools under it.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Db, MainDb, Users, database, membership, named, user};
use pravel_orm::{Database, OrmError, Repository, sea_orm, sqlx};
use sea_orm::{
    ColumnTrait, DbBackend, DbErr, DeriveIntoActiveModel, EntityTrait, IntoActiveModel,
    MockDatabase, QueryOrder, Set,
};
use sea_orm::{ConnectionTrait, sea_query::IntoCondition};

/// A request body that becomes an active model.
#[derive(DeriveIntoActiveModel)]
#[sea_orm(active_model = "user::ActiveModel")]
struct NewUser {
    /// The name of the new user.
    name: String,
}

/// `find`, `find_by`, `find_one_by`, `find_one_by_id`, `count` and `count_by` on an empty table.
#[tokio::test]
async fn reading_an_empty_table() {
    let db = database().await;
    let users: Users = db.repository();
    let by_name = || user::Column::Name.eq("Ada");
    assert!(users.find().await.unwrap().is_empty());
    assert!(users.find_by(by_name()).await.unwrap().is_empty());
    assert_eq!(users.find_one_by(by_name()).await.unwrap(), None);
    assert_eq!(users.find_one_by_id(1).await.unwrap(), None);
    assert_eq!(users.count().await.unwrap(), 0);
    assert_eq!(users.count_by(by_name()).await.unwrap(), 0);
}

/// The same methods with a row that matches and with none that does.
#[tokio::test]
async fn reading_hits_and_misses() {
    let db = database().await;
    let users: Users = db.repository();
    let ada = users.insert(named("Ada")).await.unwrap();
    let bob = users.insert(named("Bob")).await.unwrap();
    let name = |name: &str| user::Column::Name.eq(name);

    assert_eq!(users.find().await.unwrap().len(), 2);
    assert_eq!(
        users.find_by(name("Bob")).await.unwrap(),
        std::slice::from_ref(&bob)
    );
    assert!(users.find_by(name("Eve")).await.unwrap().is_empty());
    assert_eq!(
        users.find_one_by(name("Ada")).await.unwrap(),
        Some(ada.clone())
    );
    assert_eq!(users.find_one_by(name("Eve")).await.unwrap(), None);
    assert_eq!(users.find_one_by_id(bob.id).await.unwrap(), Some(bob));
    assert_eq!(users.find_one_by_id(99).await.unwrap(), None);
    assert_eq!(users.count().await.unwrap(), 2);
    assert_eq!(users.count_by(name("Ada")).await.unwrap(), 1);
    assert_eq!(users.count_by(name("Eve")).await.unwrap(), 0);
}

/// `insert` takes a model, an active model and a DTO, and returns the row with what the database filled in.
#[tokio::test]
async fn insert_takes_a_model_an_active_model_and_a_dto() {
    let db = database().await;
    let users: Users = db.repository();
    let model = user::Model {
        id: 10,
        name: "model".to_owned(),
    };
    assert_eq!(users.insert(model.clone()).await.unwrap(), model);
    assert_eq!(users.insert(named("active")).await.unwrap().id, 11);
    let dto = NewUser {
        name: "dto".to_owned(),
    };
    assert_eq!(users.insert(dto).await.unwrap().id, 12);
    assert_eq!(users.count().await.unwrap(), 3);
}

/// `update` writes the fields that are `Set` and returns the row; a missing row is an error.
#[tokio::test]
async fn update_writes_the_set_fields() {
    let db = database().await;
    let users: Users = db.repository();
    let mut ada = users
        .insert(named("Ada"))
        .await
        .unwrap()
        .into_active_model();
    ada.name = Set("Eve".to_owned());
    assert_eq!(users.update(ada).await.unwrap().name, "Eve");
    assert_eq!(common::names(&db).await, ["Eve"]);

    let missing = user::ActiveModel {
        id: Set(99),
        name: Set("nobody".to_owned()),
    };
    let error = users.update(missing).await.unwrap_err();
    assert!(
        matches!(
            error.downcast_ref::<DbErr>(),
            Some(DbErr::RecordNotUpdated | DbErr::RecordNotFound(_))
        ),
        "{error:?}"
    );
}

/// `delete_by_id` says whether there was a row, and `delete_by` how many.
#[tokio::test]
async fn deleting() {
    let db = database().await;
    let users: Users = db.repository();
    assert!(!users.delete_by_id(1).await.unwrap());
    assert_eq!(users.delete_by(user::Column::Id.gt(0)).await.unwrap(), 0);

    let ada = users.insert(named("Ada")).await.unwrap();
    users.insert(named("Bob")).await.unwrap();
    users.insert(named("Eve")).await.unwrap();
    assert!(users.delete_by_id(ada.id).await.unwrap());
    assert!(!users.delete_by_id(ada.id).await.unwrap());
    assert_eq!(
        users.delete_by(user::Column::Name.ne("Bob")).await.unwrap(),
        1
    );
    assert_eq!(common::names(&db).await, ["Bob"]);
}

/// A key of two columns is a tuple.
#[tokio::test]
async fn a_key_of_two_columns() {
    let db = database().await;
    let members: Repository<membership::Entity, MainDb> = db.repository();
    let row = membership::Model {
        group_id: 1,
        user_id: 2,
        role: "owner".to_owned(),
    };
    assert_eq!(members.insert(row.clone()).await.unwrap(), row);
    assert_eq!(
        members.find_one_by_id((1, 2)).await.unwrap(),
        Some(row.clone())
    );
    assert_eq!(members.find_one_by_id((2, 1)).await.unwrap(), None);
    let mut changed = row.into_active_model();
    changed.role = Set("guest".to_owned());
    assert_eq!(members.update(changed).await.unwrap().role, "guest");
    assert!(!members.delete_by_id((2, 1)).await.unwrap());
    assert!(members.delete_by_id((1, 2)).await.unwrap());
}

/// Every query of SeaORM runs on the connection of a repository, and plain SQL on the pool.
#[tokio::test]
async fn sea_orm_and_plain_sql_use_the_same_database() {
    let db = database().await;
    let users: Users = db.repository();
    users.insert(named("Bob")).await.unwrap();
    users.insert(named("Ada")).await.unwrap();
    let ordered = user::Entity::find()
        .order_by_asc(user::Column::Name)
        .all(users.connection())
        .await
        .unwrap();
    assert_eq!(ordered.first().unwrap().name, "Ada");
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(db.sqlite_pool().unwrap())
        .await
        .unwrap();
    assert_eq!(total, 2);
}

/// OR-9: a database error arrives as `pravel::Result` with the `DbErr` of SeaORM inside.
#[tokio::test]
async fn errors_hold_the_error_of_sea_orm() {
    let db = database().await;
    let users: Users = db.repository();
    users.insert(named("Ada")).await.unwrap();
    let error = users.insert(named("Ada")).await.unwrap_err();
    assert!(error.downcast_ref::<DbErr>().is_some(), "{error:?}");
}

/// OR-8: two repositories of one database share its pool and see the same rows.
#[tokio::test]
async fn repositories_share_the_pool() {
    let db = database().await;
    let first: Users = db.repository();
    let second: Users = db.repository();
    first.insert(named("Ada")).await.unwrap();
    assert_eq!(second.count().await.unwrap(), 1);
}

/// `from_connection` takes a mock of SeaORM, and OR-14: a pool of another kind is an error, not a panic.
#[tokio::test]
async fn a_mock_database() {
    let row = user::Model {
        id: 1,
        name: "mock".to_owned(),
    };
    let connection = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[row.clone()]])
        .into_connection();
    let db: Db = Database::from_connection(connection);
    let users: Users = db.repository();
    assert_eq!(users.find().await.unwrap(), [row]);
    assert_eq!(
        db.sqlite_pool().err(),
        Some(OrmError::WrongDatabase("SQLite"))
    );
}

/// OR-14: a SQLite database has no pool of PostgreSQL.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn sqlite_has_no_postgres_pool() {
    let db = database().await;
    let error = db.postgres_pool().unwrap_err();
    assert_eq!(error.to_string(), "this database is not PostgreSQL");
}

/// OR-14: a SQLite database has no pool of MySQL.
#[cfg(feature = "mysql")]
#[tokio::test]
async fn sqlite_has_no_mysql_pool() {
    let db = database().await;
    let error = db.mysql_pool().unwrap_err();
    assert_eq!(error.to_string(), "this database is not MySQL");
}

/// Gauges, with an unsigned key and an unsigned value.
mod gauge {
    use sea_orm::entity::prelude::*;

    /// One gauge.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "gauges")]
    pub struct Model {
        /// The key, chosen by the caller.
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: u64,
        /// The reading.
        pub level: u64,
    }

    /// No relations are declared.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// The repository of the gauges.
type Gauges = Repository<gauge::Entity, MainDb>;

/// The first number that SQLite cannot take.
const TOO_LARGE: u64 = i64::MAX as u64 + 1;

/// Returns a database with an empty table of gauges.
async fn gauges() -> std::sync::Arc<Db> {
    let db = database().await;
    db.connection()
        .execute_unprepared(
            "CREATE TABLE gauges (id INTEGER PRIMARY KEY NOT NULL, level INTEGER NOT NULL)",
        )
        .await
        .unwrap();
    db
}

/// Asserts that `result` is the refusal of a number too large for the database, without the number in it.
fn assert_too_large<T: std::fmt::Debug>(result: pravel::Result<T>) {
    let error = result.unwrap_err();
    assert!(
        matches!(
            error.downcast_ref::<DbErr>(),
            Some(DbErr::TryIntoErr { .. })
        ),
        "{error:?}"
    );
    let text = format!("{error} {error:?}");
    assert!(!text.contains(&TOO_LARGE.to_string()), "{text}");
    assert!(!text.contains(&u64::MAX.to_string()), "{text}");
}

/// A filter on a level that is too large.
fn too_high() -> impl IntoCondition {
    gauge::Column::Level.eq(u64::MAX).into_condition()
}

/// Writes a gauge with plain SQL: SeaORM cannot read a `u64` column of SQLite, so `insert` cannot return the row.
async fn put(db: &Db, id: u64, level: u64) {
    let sql = format!("INSERT INTO gauges (id, level) VALUES ({id}, {level})");
    db.connection().execute_unprepared(&sql).await.unwrap();
}

/// Returns `future` back; it compiles only when the future can move between threads, as in a handler.
fn sendable<F: Future + Send>(future: F) -> F {
    future
}

/// `find_one_by_id` and `delete_by_id` refuse a key that is too large.
#[tokio::test]
async fn a_key_too_large_is_an_error() {
    let db = gauges().await;
    let gauges: Gauges = db.repository();
    for key in [TOO_LARGE, u64::MAX] {
        assert_too_large(gauges.find_one_by_id(key).await);
        assert_too_large(gauges.delete_by_id(key).await);
    }
}

/// `find_by`, `find_one_by`, `count_by` and `delete_by` refuse a value that is too large in their filter.
#[tokio::test]
async fn a_filter_too_large_is_an_error() {
    let db = gauges().await;
    let gauges: Gauges = db.repository();
    assert_too_large(gauges.find_by(too_high()).await);
    assert_too_large(gauges.find_one_by(too_high()).await);
    assert_too_large(gauges.count_by(too_high()).await);
    assert_too_large(gauges.delete_by(too_high()).await);
    let among = || gauge::Column::Id.is_in([1, u64::MAX]);
    assert_too_large(gauges.find_by(among()).await);
}

/// `insert` and `update` refuse a key or a field that is too large, and write nothing.
#[tokio::test]
async fn a_row_too_large_is_an_error() {
    let db = gauges().await;
    let gauges: Gauges = db.repository();
    let row = |id, level| gauge::Model { id, level };
    assert_too_large(gauges.insert(row(u64::MAX, 1)).await);
    assert_too_large(gauges.insert(row(1, u64::MAX)).await);
    assert_eq!(gauges.count().await.unwrap(), 0);

    put(&db, 1, 2).await;
    let mut changed = row(1, 2).into_active_model();
    changed.level = Set(u64::MAX);
    assert_too_large(gauges.update(changed).await);
    let mut missing = row(u64::MAX, 2).into_active_model();
    missing.level = Set(3);
    assert_too_large(gauges.update(missing).await);
    // Without a field that is `Set`, SeaORM only reads the row of the key.
    assert_too_large(gauges.update(row(u64::MAX, 2).into_active_model()).await);
    assert_eq!(gauges.count().await.unwrap(), 1);
    let kept = gauge::Column::Level.eq(2_u64);
    assert_eq!(gauges.count_by(kept).await.unwrap(), 1);
}

/// The same refusals inside a transaction, which goes on afterwards.
#[tokio::test]
async fn too_large_in_a_transaction_is_an_error() {
    let db = gauges().await;
    let gauges: Gauges = db.repository();
    let tx = db.begin().await.unwrap();
    let inside = gauges.with_transaction(&tx);
    let row = |id, level| gauge::Model { id, level };
    assert_too_large(sendable(inside.find_one_by_id(u64::MAX)).await);
    assert_too_large(sendable(inside.find_by(too_high())).await);
    assert_too_large(sendable(inside.find_one_by(too_high())).await);
    assert_too_large(sendable(inside.count_by(too_high())).await);
    assert_too_large(sendable(inside.insert(row(u64::MAX, 1))).await);
    assert_too_large(sendable(inside.update(row(u64::MAX, 1).into_active_model())).await);
    assert_too_large(sendable(inside.delete_by_id(u64::MAX)).await);
    assert_too_large(sendable(inside.delete_by(too_high())).await);
    assert_eq!(
        inside.count_by(gauge::Column::Id.eq(1_u64)).await.unwrap(),
        0
    );
    tx.execute("INSERT INTO gauges (id, level) VALUES (1, 2)", [])
        .await
        .unwrap();
    assert!(inside.delete_by_id(1_u64).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(gauges.count().await.unwrap(), 0);
}

/// `i64::MAX` as a `u64` is sent by every method. SeaORM cannot read a `u64` column of SQLite back, so the rows are
/// only counted.
#[tokio::test]
async fn the_largest_number_of_the_database_works() {
    let db = gauges().await;
    let gauges: Gauges = db.repository();
    let largest = i64::MAX as u64;
    let row = gauge::Model {
        id: largest,
        level: largest,
    };
    let level = || gauge::Column::Level.eq(largest);
    assert_eq!(gauges.find_one_by_id(largest).await.unwrap(), None);
    assert!(gauges.find_by(level()).await.unwrap().is_empty());
    assert_eq!(gauges.find_one_by(level()).await.unwrap(), None);

    // The row is written; only reading it back fails.
    let error = gauges.insert(row.clone()).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<DbErr>(), Some(DbErr::Type(_))),
        "{error:?}"
    );
    assert_eq!(gauges.count_by(level()).await.unwrap(), 1);
    assert_eq!(gauges.delete_by(level()).await.unwrap(), 1);

    let mut changed = row.into_active_model();
    changed.level = Set(largest);
    let error = gauges.update(changed).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref::<DbErr>(), Some(DbErr::RecordNotUpdated)),
        "{error:?}"
    );
    put(&db, largest, 1).await;
    assert!(gauges.delete_by_id(largest).await.unwrap());
}
