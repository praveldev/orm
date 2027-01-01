//! Each method of `Repository`, with a hit, a miss and an empty table, and the pools under it.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Db, MainDb, Products, Users, database, item, membership, named, product, user};
use pravel::ModuleOptions;
use pravel::prelude::*;
use pravel_orm::{
    Database, EntityTarget, FindOptions, LockMode, OrmError, OrmExceptionFilter, OrmModule,
    OrmOptions, Repository, SoftDelete, SoftDeleteRepository, sea_orm, sqlx,
};
use pravel_testing::{Test, request};
use sea_orm::{
    ColumnTrait, Condition, DatabaseConnection, DbBackend, DbErr, DeriveIntoActiveModel,
    DerivePartialModel, EntityTrait, IntoActiveModel, LoaderTrait, MockDatabase, NotSet, Order,
    QueryOrder, Set, Unchanged,
};
use sea_orm::{ConnectionTrait, sea_query::IntoCondition};

/// A request body that becomes an active model.
#[derive(DeriveIntoActiveModel)]
#[sea_orm(active_model = "user::ActiveModel")]
struct NewUser {
    /// The name of the new user.
    name: String,
}

/// `find_all`, `find`, `find_one`, `find_one_by_id`, `count` and `count_by` on an empty table.
#[tokio::test]
async fn reading_an_empty_table() {
    let db = database().await;
    let users: Users = db.repository();
    let by_name = || user::Column::Name.eq("Ada");
    assert!(users.find_all().await.unwrap().is_empty());
    assert!(users.find(by_name()).await.unwrap().is_empty());
    assert_eq!(users.find_one(by_name()).await.unwrap(), None);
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

    assert_eq!(users.find_all().await.unwrap().len(), 2);
    assert_eq!(
        users.find(name("Bob")).await.unwrap(),
        std::slice::from_ref(&bob)
    );
    assert!(users.find(name("Eve")).await.unwrap().is_empty());
    assert_eq!(
        users.find_one(name("Ada")).await.unwrap(),
        Some(ada.clone())
    );
    assert_eq!(users.find_one(name("Eve")).await.unwrap(), None);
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
    assert_eq!(users.find_all().await.unwrap(), [row]);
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

/// `find`, `find_one`, `count_by` and `delete_by` refuse a value that is too large in their filter.
#[tokio::test]
async fn a_filter_too_large_is_an_error() {
    let db = gauges().await;
    let gauges: Gauges = db.repository();
    assert_too_large(gauges.find(too_high()).await);
    assert_too_large(gauges.find_one(too_high()).await);
    assert_too_large(gauges.find_one_or_fail(too_high()).await);
    assert_too_large(gauges.count_by(too_high()).await);
    assert_too_large(gauges.delete_by(too_high()).await);
    let among = || gauge::Column::Id.is_in([1, u64::MAX]);
    assert_too_large(gauges.find(among()).await);
}

/// OR-45: `FindOptions`, `increment`, `insert_many`, `upsert` and `save` refuse a value that is too large.
#[tokio::test]
async fn new_methods_refuse_too_large_values() {
    let db = gauges().await;
    let gauges: Gauges = db.repository();
    put(&db, 1, 2).await;
    let row = |id, level| gauge::Model { id, level };
    assert_too_large(gauges.find_with(FindOptions::new().take(u64::MAX)).await);
    assert_too_large(gauges.find_with(FindOptions::new().skip(TOO_LARGE)).await);
    let filtered = FindOptions::new().filter(too_high());
    assert_too_large(gauges.find_and_count(filtered).await);
    let one = gauge::Column::Id.eq(1_u64);
    assert_too_large(gauges.increment(one, gauge::Column::Level, u64::MAX).await);
    assert_too_large(gauges.insert_many([row(2, u64::MAX)]).await);
    assert_too_large(gauges.upsert([row(2, u64::MAX)], [gauge::Column::Id]).await);
    assert_too_large(gauges.save(row(u64::MAX, 1)).await);
    let kept = gauge::Column::Level.eq(2_u64);
    assert_eq!(gauges.count_by(kept).await.unwrap(), 1);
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
    assert_too_large(sendable(inside.find(too_high())).await);
    assert_too_large(sendable(inside.find_one(too_high())).await);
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
    assert!(gauges.find(level()).await.unwrap().is_empty());
    assert_eq!(gauges.find_one(level()).await.unwrap(), None);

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

/// Returns the repository of the products in a new database.
async fn products() -> (std::sync::Arc<Db>, Products) {
    let db = database().await;
    let products = db.repository();
    (db, products)
}

/// Returns the names of `rows`, in their order.
fn titles(rows: &[product::Model]) -> Vec<&str> {
    rows.iter().map(|row| row.name.as_str()).collect()
}

/// OR-46 to OR-48: filters are joined, orders apply in turn, and the count ignores `skip` and `take`.
#[tokio::test]
async fn options_filter_order_and_page() {
    let (_db, products) = products().await;
    let rows = (0..10).map(|i| item(&format!("p{i}"), i % 3));
    assert_eq!(products.insert_many(rows).await.unwrap(), 10);
    let options = || {
        FindOptions::new()
            .filter(product::Column::Stock.gte(1))
            .filter(product::Column::Name.ne("p1"))
            .order_by(product::Column::Stock, Order::Desc)
            .order_by_asc(product::Column::Name)
    };
    let (rows, count) = products
        .find_and_count(options().skip(1).take(3))
        .await
        .unwrap();
    assert_eq!(titles(&rows), ["p5", "p8", "p4"]);
    assert_eq!(count, 5);
    let (rows, count) = products.find_and_count(options().skip(9)).await.unwrap();
    assert!(rows.is_empty());
    assert_eq!(count, 5);
    let first = products.find_one_with(options().take(0)).await.unwrap();
    assert_eq!(first.unwrap().name, "p2");
    assert!(
        products
            .find_with(options().take(0))
            .await
            .unwrap()
            .is_empty()
    );
    let rest = FindOptions::new()
        .order_by_desc(product::Column::Id)
        .skip(8);
    assert_eq!(
        titles(&products.find_with(rest).await.unwrap()),
        ["p1", "p0"]
    );
}

/// Returns a repository of the products on `connection`, a mock.
fn on_mock(connection: &DatabaseConnection) -> Products {
    let db: Db = Database::from_connection(connection.clone());
    db.repository()
}

/// Returns a mock of `backend` that answers `queries` queries with no row.
fn mock(backend: DbBackend, queries: usize) -> DatabaseConnection {
    let none = (0..queries).map(|_| Vec::<product::Model>::new());
    MockDatabase::new(backend)
        .append_query_results(none)
        .into_connection()
}

/// The name of a product, and nothing else.
#[derive(Debug, PartialEq, DerivePartialModel)]
#[sea_orm(entity = "product::Entity")]
struct Title {
    /// The name.
    name: String,
}

/// OR-47 and OR-49 in the statements: `LIMIT` is there before `OFFSET`, and `find_as` selects its columns only.
#[tokio::test]
async fn statements_of_the_options() {
    for backend in [DbBackend::MySql, DbBackend::Postgres] {
        let connection = mock(backend, 2);
        let products = on_mock(&connection);
        products
            .find_with(FindOptions::new().skip(1))
            .await
            .unwrap();
        products.find_as::<Title>(FindOptions::new()).await.unwrap();
        drop(products);
        let log = format!("{:?}", connection.into_transaction_log());
        let (skipped, partial) = log.split_once("}, Transaction").unwrap();
        let limit = skipped.find("LIMIT").unwrap();
        assert!(limit < skipped.find("OFFSET").unwrap(), "{log}");
        assert!(
            partial.contains("name") && !partial.contains("stock"),
            "{log}"
        );
    }
}

/// OR-49: the rows of `find_as` and `find_one_as`.
#[tokio::test]
async fn selected_columns() {
    let (_db, products) = products().await;
    products.insert(item("Ada", 1)).await.unwrap();
    let title = Title {
        name: "Ada".to_owned(),
    };
    let found = products.find_as::<Title>(FindOptions::new()).await.unwrap();
    assert_eq!(found, std::slice::from_ref(&title));
    let found = products.find_one_as::<Title>(FindOptions::new()).await;
    assert_eq!(found.unwrap(), Some(title));
}

/// OR-50 and OR-51: the lookups that must find a row, and `exists_by`.
#[tokio::test]
async fn rows_that_must_be_there() {
    let (_db, products) = products().await;
    let secret = || product::Column::Name.eq("secret-7f");
    assert!(!products.exists_by(secret()).await.unwrap());
    let errors = [
        products.find_one_or_fail(secret()).await.unwrap_err(),
        products.find_one_by_id_or_fail(99).await.unwrap_err(),
    ];
    for error in errors {
        assert!(
            matches!(
                error.downcast_ref::<DbErr>(),
                Some(DbErr::RecordNotFound(_))
            ),
            "{error:?}"
        );
        let text = error.to_string();
        assert!(text.contains("no row of `products` matches"), "{text}");
        assert!(!text.contains("secret-7f"), "{text}");
    }
    let row = products.insert(item("secret-7f", 1)).await.unwrap();
    assert!(products.exists_by(secret()).await.unwrap());
    assert_eq!(products.find_one_or_fail(secret()).await.unwrap(), row);
    assert_eq!(products.find_one_by_id_or_fail(row.id).await.unwrap(), row);
}

/// The marker of a database for the application of the next test.
struct AppDb;

impl ModuleOptions for AppDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with the tables.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(common::memory_options())
    }
}

/// A route that looks up a product that is not there.
#[injectable]
impl MissingController {
    pub(self) fn constructor(db: Database<AppDb>);
}

#[controller("missing")]
impl MissingController {
    /// Fails, as there is no product.
    #[get]
    pub async fn show() -> Result<String> {
        let products = self.db.repository::<product::Entity>();
        Ok(products.find_one_by_id_or_fail(1).await?.name)
    }
}

/// The application with the filter.
#[module(
    imports = [OrmModule<AppDb>],
    controllers = [MissingController],
    providers = [{ provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct MissingModule;

/// OR-50: with `OrmExceptionFilter` the answer is 404.
#[tokio::test]
async fn a_missing_row_is_not_found() {
    let module = Test::create_testing_module::<MissingModule>()
        .compile()
        .await
        .unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    let response = request(&app).get("/missing").send().await.unwrap();
    assert_eq!(response.status, StatusCode::NOT_FOUND);
}

/// OR-56: one statement writes all rows or none, and rows with different columns are refused.
#[tokio::test]
async fn inserting_many() {
    let (_db, products) = products().await;
    let none: [product::ActiveModel; 0] = [];
    assert_eq!(products.insert_many(none).await.unwrap(), 0);
    let uneven = [
        item("a", 1),
        product::ActiveModel {
            grade: Set(2),
            ..item("b", 1)
        },
    ];
    let error = sendable(products.insert_many(uneven)).await.unwrap_err();
    assert!(error.to_string().contains("same columns"), "{error}");
    let empty = [product::ActiveModel::default()];
    assert!(products.insert_many(empty).await.is_err());
    let twice = [item("a", 1), item("b", 2), item("a", 3)];
    assert!(products.insert_many(twice).await.is_err());
    assert_eq!(products.count().await.unwrap(), 0);
    let three = vec![item("a", 1), item("b", 2), item("c", 3)];
    assert_eq!(products.insert_many(three).await.unwrap(), 3);
    assert_eq!(products.count().await.unwrap(), 3);
}

/// OR-58 and OR-59: conditional writes return the number of the rows that matched.
#[tokio::test]
async fn writing_the_rows_that_match() {
    let (_db, products) = products().await;
    let rows = [item("a", 5), item("b", 1)];
    products.insert_many(rows).await.unwrap();
    let a = || product::Column::Name.eq("a");
    let grade = |grade| product::ActiveModel {
        grade: Set(grade),
        ..Default::default()
    };
    assert_eq!(products.update_by(a(), grade(7)).await.unwrap(), 1);
    assert_eq!(products.update_by(a(), grade(7)).await.unwrap(), 1);
    let nothing = product::ActiveModel::default();
    assert_eq!(products.update_by(a(), nothing).await.unwrap(), 0);
    assert_eq!(
        products
            .count_by(product::Column::Grade.eq(7))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        products
            .update_by(Condition::all(), grade(3))
            .await
            .unwrap(),
        2
    );

    let stock = product::Column::Stock;
    let enough = |n: i64| Condition::all().add(a()).add(product::Column::Stock.gte(n));
    assert_eq!(products.decrement(enough(6), stock, 6).await.unwrap(), 0);
    assert_eq!(products.decrement(enough(2), stock, 2).await.unwrap(), 1);
    assert_eq!(products.increment(a(), stock, 10).await.unwrap(), 1);
    assert_eq!(products.increment(a(), stock, -1).await.unwrap(), 1);
    let row = products.find_one_or_fail(a()).await.unwrap();
    assert_eq!((row.stock, row.grade), (12, 3));
    let ratio = product::Column::Ratio;
    assert_eq!(products.increment(a(), ratio, 1.0).await.unwrap(), 1);
    assert_eq!(products.find_one_or_fail(a()).await.unwrap().ratio, None);
}

/// OR-53: `save` inserts without a key, and with a key that no row has.
#[tokio::test]
async fn save_inserts() {
    let (db, products) = products().await;
    let first = sendable(products.save(item("a", 1))).await.unwrap();
    let given = product::ActiveModel {
        id: Set(40),
        ..item("b", 2)
    };
    assert_eq!(products.save(given).await.unwrap().id, 40);
    assert_ne!(first.id, 40);
    assert_eq!(products.count().await.unwrap(), 2);

    let members: Repository<membership::Entity, MainDb> = db.repository();
    let row = |user_id, role: &str| membership::Model {
        group_id: 1,
        user_id,
        role: role.to_owned(),
    };
    members.save(row(2, "owner")).await.unwrap();
    members.save(row(3, "guest")).await.unwrap();
    members.save(row(2, "guest")).await.unwrap();
    assert_eq!(members.count().await.unwrap(), 2);
    let found = members.find_one_by_id((1, 2)).await.unwrap().unwrap();
    assert_eq!(found.role, "guest");
}

/// OR-54 and OR-55: `save` writes what differs, and runs the hooks only when it writes; `update_by` runs none.
#[tokio::test]
async fn save_updates_what_differs() {
    let (_db, products) = products().await;
    let mut row = products.insert(item("a", 1)).await.unwrap();
    let saves = || product::SAVES.get();

    let before = saves();
    assert_eq!(products.save(row.clone()).await.unwrap(), row);
    assert_eq!(saves(), before, "an equal model sends no UPDATE");
    row.grade = 4;
    assert_eq!(products.save(row.clone()).await.unwrap(), row);
    assert_eq!(saves(), before + 1);

    let other = product::ActiveModel {
        stock: Set(50),
        ..Default::default()
    };
    products.update_by(Condition::all(), other).await.unwrap();
    assert_eq!(saves(), before + 1);
    let mut renamed = row.into_active_model();
    renamed.name = Set("b".to_owned());
    renamed.ratio = NotSet;
    let saved = products.save(renamed).await.unwrap();
    assert_eq!(
        (saved.name.as_str(), saved.stock, saved.grade),
        ("b", 50, 4)
    );
    let unchanged = product::ActiveModel {
        id: Unchanged(saved.id),
        name: Set("b".to_owned()),
        ..Default::default()
    };
    assert_eq!(products.save(unchanged).await.unwrap(), saved);
    assert_eq!(saves(), before + 2);
}

/// OR-57: `upsert` inserts, then updates the set columns of the row with the same unique value.
#[tokio::test]
async fn upserting() {
    let (_db, products) = products().await;
    let name = [product::Column::Name];
    let row = product::ActiveModel {
        ratio: Set(Some(0.5)),
        ..item("a", 1)
    };
    products.upsert([row], name).await.unwrap();
    let first = products.find_one_or_fail(Condition::all()).await.unwrap();
    let again = product::ActiveModel {
        id: Set(first.id + 10),
        ..item("a", 9)
    };
    sendable(products.upsert([again], name)).await.unwrap();
    let expected = product::Model {
        stock: 9,
        ..first.clone()
    };
    assert_eq!(
        products.find_all().await.unwrap(),
        std::slice::from_ref(&expected)
    );

    let only_name = product::ActiveModel {
        name: Set("a".to_owned()),
        ..Default::default()
    };
    products.upsert([only_name], name).await.unwrap();
    assert_eq!(products.find_all().await.unwrap(), [expected]);

    let error = products.upsert([item("b", 1)], []).await.unwrap_err();
    assert!(error.to_string().contains("unique key"), "{error}");
    assert_eq!(products.count().await.unwrap(), 1);
}

/// OR-52: the aggregates, exact for large integers, and `None` without a value.
#[tokio::test]
async fn aggregates() {
    let (_db, products) = products().await;
    let (stock, ratio, grade) = (
        product::Column::Stock,
        product::Column::Ratio,
        product::Column::Grade,
    );
    let all = Condition::all;
    assert_eq!(products.sum::<i64>(stock, all()).await.unwrap(), None);
    assert_eq!(products.average(stock, all()).await.unwrap(), None);
    assert_eq!(products.minimum::<i64>(stock, all()).await.unwrap(), None);

    let large = 1_i64 << 53;
    let rows = [item("a", large), item("b", 1)];
    products.insert_many(rows).await.unwrap();
    let sum = sendable(products.sum::<i64>(stock, all())).await.unwrap();
    assert_eq!(sum, Some(large + 1));
    assert_eq!(products.sum::<f64>(grade, all()).await.unwrap(), Some(2.0));
    assert_eq!(products.average(grade, all()).await.unwrap(), Some(1.0));
    let lowest = products.minimum::<i64>(stock, all()).await.unwrap();
    assert_eq!(lowest, Some(1));
    let last = products
        .maximum::<String>(product::Column::Name, all())
        .await
        .unwrap();
    assert_eq!(last.as_deref(), Some("b"));
    assert!(products.maximum::<String>(stock, all()).await.is_err());
    assert_eq!(products.sum::<f64>(ratio, all()).await.unwrap(), None);
    assert_eq!(products.average(ratio, all()).await.unwrap(), None);
    assert_eq!(products.maximum::<f64>(ratio, all()).await.unwrap(), None);
}

/// OR-52 and OR-60 in the statements: the types of the casts, and the locks. SQLite reads the row without a lock.
#[tokio::test]
async fn statements_of_aggregates_and_locks() {
    for (backend, types) in [
        (DbBackend::MySql, ["AS SIGNED", "AS DOUBLE)"]),
        (DbBackend::Postgres, ["AS BIGINT", "AS DOUBLE PRECISION"]),
    ] {
        let connection = mock(backend, 2);
        let products = on_mock(&connection);
        let stock = product::Column::Stock;
        products.sum::<i64>(stock, Condition::all()).await.unwrap();
        products.average(stock, Condition::all()).await.unwrap();
        drop(products);
        let log = format!("{:?}", connection.into_transaction_log());
        assert!(types.iter().all(|name| log.contains(name)), "{log}");
    }
    for (mode, clause) in [
        (LockMode::PessimisticWrite, "FOR UPDATE"),
        (LockMode::PessimisticRead, "FOR SHARE"),
    ] {
        let connection = mock(DbBackend::Postgres, 1);
        let db: Db = Database::from_connection(connection.clone());
        let tx = db.begin().await.unwrap();
        let inside = tx.repository::<product::Entity>();
        let found = inside.find_one_by_with_lock(Condition::all(), mode).await;
        assert_eq!(found.unwrap(), None);
        tx.commit().await.unwrap();
        drop(db);
        let log = format!("{:?}", connection.into_transaction_log());
        assert!(log.contains(clause), "{log}");
    }
    let (db, products) = products().await;
    let row = products.insert(item("a", 1)).await.unwrap();
    let tx = db.begin().await.unwrap();
    let found = sendable(
        products
            .with_transaction(&tx)
            .find_one_by_with_lock(Condition::all(), LockMode::PessimisticWrite),
    )
    .await;
    assert_eq!(found.unwrap(), Some(row));
}

/// Orders, which have lines.
mod order {
    use sea_orm::entity::prelude::*;

    /// One order.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "orders")]
    pub struct Model {
        /// The key.
        #[sea_orm(primary_key)]
        pub id: i64,
    }

    /// The relations of an order.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {
        /// The lines of the order.
        #[sea_orm(has_many = "super::line::Entity")]
        Line,
    }

    impl Related<super::line::Entity> for Entity {
        /// Returns the relation to the lines.
        fn to() -> RelationDef {
            Relation::Line.def()
        }
    }

    impl ActiveModelBehavior for ActiveModel {}
}

/// The lines of orders.
mod line {
    use sea_orm::entity::prelude::*;

    /// One line.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "lines")]
    pub struct Model {
        /// The key.
        #[sea_orm(primary_key)]
        pub id: i64,
        /// The order, a foreign key.
        pub order_id: i64,
    }

    /// The relations of a line.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {
        /// The order of the line.
        #[sea_orm(
            belongs_to = "super::order::Entity",
            from = "Column::OrderId",
            to = "super::order::Column::Id"
        )]
        Order,
    }

    impl Related<super::order::Entity> for Entity {
        /// Returns the relation to the order.
        fn to() -> RelationDef {
            Relation::Order.def()
        }
    }

    impl ActiveModelBehavior for ActiveModel {}
}

/// Relations without one query for each row: `load_many` and `load_one` of SeaORM on the rows of a repository.
#[tokio::test]
async fn loading_relations() {
    let db = database().await;
    for statement in [
        "CREATE TABLE orders (id INTEGER PRIMARY KEY)",
        "CREATE TABLE lines (id INTEGER PRIMARY KEY, order_id INTEGER NOT NULL)",
        "INSERT INTO orders (id) VALUES (1), (2), (3)",
        "INSERT INTO lines (id, order_id) VALUES (10, 1), (11, 1), (12, 2)",
    ] {
        db.connection().execute_unprepared(statement).await.unwrap();
    }
    let orders: Repository<order::Entity, MainDb> = db.repository();
    let lines: Repository<line::Entity, MainDb> = db.repository();
    let rows = orders
        .find_with(FindOptions::new().order_by_asc(order::Column::Id))
        .await
        .unwrap();
    let loaded = rows
        .load_many(line::Entity, lines.connection())
        .await
        .unwrap();
    let counts: Vec<usize> = loaded.iter().map(Vec::len).collect();
    assert_eq!(counts, [2, 1, 0]);
    let all = lines.find_all().await.unwrap();
    let parents = all
        .load_one(order::Entity, orders.connection())
        .await
        .unwrap();
    let ids: Vec<_> = parents.into_iter().map(|row| row.unwrap().id).collect();
    assert_eq!(ids, [1, 1, 2]);
}

/// The row of `user`, as a target of repositories: what `#[entity]` writes.
impl EntityTarget for user::Model {
    type Entity = user::Entity;
}

/// The notes, which can be deleted softly, with the row as a target.
mod note {
    use pravel_orm::EntityTarget;
    use sea_orm::entity::prelude::*;

    /// One note.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "notes")]
    pub struct Model {
        /// The key, chosen by the database.
        #[sea_orm(primary_key)]
        pub id: i64,
        /// When the note was deleted.
        pub deleted_at: Option<ChronoDateTimeUtc>,
    }

    /// No relations are declared.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}

    impl EntityTarget for Model {
        type Entity = Entity;
    }

    impl pravel_orm::SoftDelete for Entity {
        const DELETED_AT: Column = Column::DeletedAt;
    }
}

/// Returns a database with the tables of the users and the notes.
async fn database_with_notes() -> std::sync::Arc<Db> {
    let db = database().await;
    db.connection()
        .execute_unprepared(
            "CREATE TABLE notes (id INTEGER PRIMARY KEY AUTOINCREMENT, deleted_at TEXT)",
        )
        .await
        .unwrap();
    db
}

/// Reads through a function that is generic over the entity, as code written before `EntityTarget`.
async fn all_of<E: EntityTrait>(
    repository: &Repository<E, MainDb>,
) -> pravel::Result<Vec<E::Model>> {
    repository.find_all().await
}

/// Reads live and deleted rows through a function that is generic over an entity with soft delete.
async fn live_and_all<E: SoftDelete>(
    repository: &SoftDeleteRepository<E, MainDb>,
) -> pravel::Result<(usize, usize)> {
    let live = repository.find_all().await?.len();
    Ok((live, repository.with_deleted().find_all().await?.len()))
}

/// A row and an entity name the same repository, injected or not, in and outside a transaction.
#[tokio::test]
async fn a_row_and_an_entity_are_the_same_target() {
    let db = database_with_notes().await;
    let by_row: Repository<user::Model, MainDb> = db.repository();
    let by_entity = db.repository::<user::Entity>();
    let ada = by_row.insert(named("Ada")).await.unwrap();
    assert_eq!(
        by_entity.find_all().await.unwrap(),
        std::slice::from_ref(&ada)
    );
    assert_eq!(
        db.repository::<user::Model>().find_all().await.unwrap(),
        all_of(&by_entity).await.unwrap()
    );

    db.transaction(async |tx| {
        let row = tx.repository::<user::Model>();
        let entity = tx.repository::<user::Entity>();
        assert_eq!(row.find_one_by_id(ada.id).await?, Some(ada.clone()));
        assert_eq!(entity.find_one_by_id(ada.id).await?, Some(ada.clone()));
        let inside = by_row.with_transaction(tx);
        assert_eq!(inside.count().await?, 1);
        Ok(())
    })
    .await
    .unwrap();
}

/// Both `soft_delete_repository` take a row or an entity, and the generic code of an entity still works.
#[tokio::test]
async fn soft_delete_takes_a_row_or_an_entity() {
    let db = database_with_notes().await;
    let by_row: SoftDeleteRepository<note::Model, MainDb> = db.soft_delete_repository();
    let by_entity = db.soft_delete_repository::<note::Entity>();
    let first = by_row.insert(note::ActiveModel::default()).await.unwrap();
    by_entity
        .insert(note::ActiveModel::default())
        .await
        .unwrap();
    assert!(by_row.soft_delete_by_id(first.id).await.unwrap());
    assert_eq!(live_and_all(&by_entity).await.unwrap(), (1, 2));
    assert_eq!(by_row.with_deleted().count().await.unwrap(), 2);

    db.transaction(async |tx| {
        let row = tx.soft_delete_repository::<note::Model>();
        let entity = tx.soft_delete_repository::<note::Entity>();
        assert_eq!(row.find_all().await?, entity.find_all().await?);
        assert!(row.restore_by_id(first.id).await?);
        assert_eq!(entity.with_deleted().count().await?, 2);
        assert_eq!(entity.count().await?, 2);
        Ok(())
    })
    .await
    .unwrap();
}

/// A provider that injects repositories of rows.
#[injectable]
impl RowService {
    pub(self) fn constructor(
        users: Repository<user::Model, MainDb>,
        notes: SoftDeleteRepository<note::Model, MainDb>,
        db: Database<MainDb>,
    );

    /// Writes a user and a note in one transaction, and returns how many of each there are.
    pub async fn add(&self) -> Result<(u64, u64)> {
        self.db
            .transaction(async |tx| {
                self.users.with_transaction(tx).insert(named("Ada")).await?;
                self.notes
                    .with_transaction(tx)
                    .insert(note::ActiveModel::default())
                    .await
            })
            .await?;
        Ok((self.users.count().await?, self.notes.count().await?))
    }
}

/// The application that lists repositories of rows.
#[module(
    imports = [OrmModule<MainDb>],
    providers = [
        RowService,
        Repository<user::Model, MainDb>,
        SoftDeleteRepository<note::Model, MainDb>,
    ],
)]
struct RowModule;

/// Repositories of rows are providers, and their futures can cross threads.
#[tokio::test]
async fn repositories_of_rows_are_injected() {
    let module = Test::create_testing_module::<RowModule>()
        .compile()
        .await
        .unwrap();
    let service = module.get::<RowService>().unwrap();
    let db = module.get::<Database<MainDb>>().unwrap();
    db.connection()
        .execute_unprepared(
            "CREATE TABLE notes (id INTEGER PRIMARY KEY AUTOINCREMENT, deleted_at TEXT)",
        )
        .await
        .unwrap();
    assert_eq!(sendable(service.add()).await.unwrap(), (1, 1));
}

/// QY1 to QY3: `find`, `find_one`, `find_all` and `find_one_or_fail` with each kind of condition, on an empty and a
/// filled table and in a transaction. An empty `Condition::all()` matches every row, an empty `Condition::any()` none.
#[tokio::test]
async fn finding_by_conditions() {
    let db = database().await;
    let users: Users = db.repository();
    let name = |name: &str| user::Column::Name.eq(name);
    assert!(users.find_all().await.unwrap().is_empty());
    assert!(users.find(Condition::all()).await.unwrap().is_empty());
    assert_eq!(users.find_one(name("Ada")).await.unwrap(), None);
    let error = users.find_one_or_fail(name("Ada")).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<DbErr>(),
        Some(DbErr::RecordNotFound(_))
    ));

    let ada = users.insert(named("Ada")).await.unwrap();
    let bob = users.insert(named("Bob")).await.unwrap();
    let both = [ada.clone(), bob.clone()];
    assert_eq!(users.find_all().await.unwrap(), both);
    assert_eq!(
        users
            .find(sea_orm::ExprTrait::or(name("Ada"), name("Bob")))
            .await
            .unwrap(),
        both
    );
    assert_eq!(users.find(Condition::all()).await.unwrap(), both);
    assert!(users.find(Condition::any()).await.unwrap().is_empty());
    assert_eq!(users.find_one(Condition::any()).await.unwrap(), None);
    let either = Condition::any().add(name("Bob")).add(name("Eve"));
    assert_eq!(
        users.find(either).await.unwrap(),
        std::slice::from_ref(&bob)
    );
    let absent = Condition::all().add_option(None::<Condition>);
    assert_eq!(users.find(absent).await.unwrap(), both);
    assert_eq!(users.find_one_or_fail(name("Bob")).await.unwrap(), bob);

    db.transaction(async |tx| {
        let users = users.with_transaction(tx);
        assert_eq!(users.find_all().await?.len(), 2);
        assert_eq!(users.find(name("Ada")).await?, std::slice::from_ref(&ada));
        assert_eq!(users.find_one(name("Ada")).await?, Some(ada.clone()));
        assert_eq!(users.find_one_or_fail(name("Ada")).await?, ada.clone());
        Ok(())
    })
    .await
    .unwrap();
}

/// QY4: the old names give the result of the new ones, without a warning.
#[tokio::test]
#[deny(warnings)]
async fn the_old_names_are_the_same_as_the_new_ones() {
    let db = database().await;
    let users: Users = db.repository();
    users.insert(named("Ada")).await.unwrap();
    let name = |name: &str| user::Column::Name.eq(name);
    for wanted in ["Ada", "Eve"] {
        assert_eq!(
            users.find_by(name(wanted)).await.unwrap(),
            users.find(name(wanted)).await.unwrap()
        );
        assert_eq!(
            users.find_one_by(name(wanted)).await.unwrap(),
            users.find_one(name(wanted)).await.unwrap()
        );
        assert_eq!(
            users.find_one_by_or_fail(name(wanted)).await.ok(),
            users.find_one_or_fail(name(wanted)).await.ok()
        );
    }
}
