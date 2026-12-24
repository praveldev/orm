//! Plain SQL on `Database` and `Transaction`, on SQLite in memory (OR-29 to OR-41).

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use std::{collections::BTreeMap, time::Duration};

use common::{Db, MainDb, capture_log, database, log, user};
use pravel::prelude::*;
use pravel_orm::{
    Database, OrmExceptionFilter, OrmModule, OrmOptions, prelude::FromQueryResult, sea_orm, sqlx,
};
use pravel_testing::{Test, TestingModule, request};
use sea_orm::{
    DatabaseConnection, DbBackend, DbErr, MockDatabase, MockExecResult, QueryResult,
    Transaction as Sent, Value as Parameter,
};
use serde_json::{Value as Json, json};
use sqlx::AssertSqlSafe;

/// Runs `$body` with `$on` as a new database, and again with `$on` as a transaction on another new one.
macro_rules! on_each {
    (|$on:ident| $body:block) => {{
        {
            let db = database().await;
            let $on: &Db = &db;
            $body
        }
        {
            let db = database().await;
            let tx = db.begin().await.unwrap();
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

/// A row with the attributes of the derive.
#[derive(Debug, PartialEq, FromQueryResult)]
struct Derived {
    #[sea_orm(from_alias = "n")]
    label: String,
    #[sea_orm(skip)]
    skipped: u8,
    #[sea_orm(nested)]
    user: user::Model,
}

/// A row whose mapping is written by hand.
#[derive(Debug, PartialEq)]
struct ByHand {
    name: String,
}

impl FromQueryResult for ByHand {
    /// Reads the row. Fails when the column is missing or has another type.
    fn from_query_result(row: &QueryResult, prefix: &str) -> Result<Self, DbErr> {
        Ok(Self {
            name: row.try_get(prefix, "name")?,
        })
    }
}

/// A row with a field that must be there.
#[derive(Debug, FromQueryResult)]
struct Required {
    #[allow(dead_code)]
    nickname: String,
}

/// A row with a field that may be missing.
#[derive(Debug, FromQueryResult)]
struct Optional {
    nickname: Option<String>,
}

/// A row with one number.
#[derive(Debug, FromQueryResult)]
struct Number {
    #[allow(dead_code)]
    id: i64,
}

/// One column for each type of parameter.
type Mixed = (String, i64, bool, Vec<u8>, Option<String>);

/// Returns whether `error` is a `DbErr::Type`.
fn is_type_error(error: &Exception) -> bool {
    matches!(error.downcast_ref::<DbErr>(), Some(DbErr::Type(_)))
}

/// OR-29 and OR-30: columns fill fields by name, also into the model of an entity, and no rows are an empty list.
#[tokio::test]
async fn rows_are_read_by_name() {
    on_each!(|on| {
        let none: Vec<Reversed> = on.query("SELECT id, name FROM users", []).await.unwrap();
        assert!(none.is_empty());
        on.execute("INSERT INTO users (name) VALUES (?)", ["Ada".into()])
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
            .query::<user::Model>("SELECT * FROM users", [])
            .await
            .unwrap();
        assert_eq!(
            models,
            [user::Model {
                id: 1,
                name: "Ada".to_owned()
            }]
        );
    });
}

/// OR-30: the attributes of the derive work, and so does a mapping by hand.
#[tokio::test]
async fn derive_attributes_and_a_mapping_by_hand() {
    on_each!(|on| {
        on.execute("INSERT INTO users (name) VALUES ('Ada')", [])
            .await
            .unwrap();
        let derived: Option<Derived> = on
            .query_one("SELECT id, name, 'the first' AS n FROM users", [])
            .await
            .unwrap();
        let expected = Derived {
            label: "the first".to_owned(),
            skipped: 0,
            user: user::Model {
                id: 1,
                name: "Ada".to_owned(),
            },
        };
        assert_eq!(derived, Some(expected));
        let by_hand: Vec<ByHand> = on.query("SELECT name FROM users", []).await.unwrap();
        assert_eq!(
            by_hand,
            [ByHand {
                name: "Ada".to_owned()
            }]
        );
    });
}

/// OR-31: a misspelt alias fails for a `String` and gives `None` for an `Option`.
#[tokio::test]
async fn a_misspelt_name() {
    on_each!(|on| {
        let sql = "SELECT 'Ada' AS nick_name";
        let error = on.query::<Required>(sql, []).await.unwrap_err();
        assert!(
            matches!(error.downcast_ref::<DbErr>(), Some(DbErr::Query(_))),
            "{error:?}"
        );
        assert!(on.query_one::<Required>(sql, []).await.is_err());
        let optional = on.query_one::<Optional>(sql, []).await.unwrap().unwrap();
        assert_eq!(optional.nickname, None);
    });
}

/// OR-32: columns are read by position, up to 12, and too few are an error, also when the last is an `Option`.
#[tokio::test]
async fn rows_are_read_by_position() {
    type Twelve = (i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64);
    on_each!(|on| {
        let three: Vec<(i64, String, bool)> =
            on.query_tuples("SELECT 1, 'Ada', 1, 4", []).await.unwrap();
        assert_eq!(three, [(1, "Ada".to_owned(), true)]);
        let single: Option<i64> = on.query_one_tuple("SELECT 5", []).await.unwrap();
        assert_eq!(single, Some(5));
        let wrapped: Vec<(i64,)> = on.query_tuples("SELECT 5", []).await.unwrap();
        assert_eq!(wrapped, [(5,)]);
        let twelve: Option<Twelve> = on
            .query_one_tuple("SELECT 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12", [])
            .await
            .unwrap();
        assert_eq!(twelve, Some((1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12)));
        assert!(on.query_tuples::<(i64, i64)>("SELECT 1", []).await.is_err());
        assert!(
            on.query_one_tuple::<(i64, Option<i64>)>("SELECT 1", [])
                .await
                .is_err()
        );
    });
}

/// OR-33: `NULL` is an error for a `String` and `None` for an `Option`.
#[tokio::test]
async fn null_needs_an_option() {
    on_each!(|on| {
        let error = on
            .query_one_tuple::<String>("SELECT NULL", [])
            .await
            .unwrap_err();
        assert!(is_type_error(&error), "{error:?}");
        let error = on
            .query::<Required>("SELECT NULL AS nickname", [])
            .await
            .unwrap_err();
        assert!(is_type_error(&error), "{error:?}");
        let value: Option<Option<String>> = on.query_one_tuple("SELECT NULL", []).await.unwrap();
        assert_eq!(value, Some(None));
    });
}

/// OR-34: a count is an `i64`, a `u64` fails when it is read, and `EXISTS` is a `bool`.
#[tokio::test]
async fn the_types_of_counts() {
    on_each!(|on| {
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
async fn the_first_row() {
    on_each!(|on| {
        let sql = "SELECT name FROM users ORDER BY name";
        assert_eq!(on.query_one_tuple::<String>(sql, []).await.unwrap(), None);
        assert!(
            on.query_one::<user::Model>("SELECT * FROM users", [])
                .await
                .unwrap()
                .is_none()
        );
        on.execute("INSERT INTO users (name) VALUES ('Bob')", [])
            .await
            .unwrap();
        assert_eq!(
            on.query_one_tuple::<String>(sql, []).await.unwrap(),
            Some("Bob".to_owned())
        );
        on.execute("INSERT INTO users (name) VALUES ('Ada')", [])
            .await
            .unwrap();
        assert_eq!(
            on.query_one_tuple::<String>(sql, []).await.unwrap(),
            Some("Ada".to_owned())
        );
        let first: Option<ByHand> = on.query_one(sql, []).await.unwrap();
        assert_eq!(first.unwrap().name, "Ada");
        let all: Vec<String> = on.query_tuples(sql, []).await.unwrap();
        assert_eq!(all, ["Ada", "Bob"]);
    });
}

/// OR-36: every parameter is bound, a missing one is `NULL` in SQLite, and a number can be used twice.
#[tokio::test]
async fn parameters_are_bound() {
    on_each!(|on| {
        let hostile = "'); DROP TABLE users; --";
        on.execute("INSERT INTO users (name) VALUES (?)", [hostile.into()])
            .await
            .unwrap();
        let stored: Option<String> = on
            .query_one_tuple("SELECT name FROM users", [])
            .await
            .unwrap();
        assert_eq!(stored.as_deref(), Some(hostile));

        let row: Option<Mixed> = on
            .query_one_tuple(
                "SELECT ?, ?, ?, ?, ?",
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

        let made: Vec<pravel_orm::sea_orm::Value> = (1..=3).map(Into::into).collect();
        let sum: Option<i64> = on.query_one_tuple("SELECT ? + ? + ?", made).await.unwrap();
        assert_eq!(sum, Some(6));
        let missing: Option<(i64, Option<i64>)> =
            on.query_one_tuple("SELECT ?, ?", [1.into()]).await.unwrap();
        assert_eq!(missing, Some((1, None)));
        let twice: Option<(i64, i64)> = on
            .query_one_tuple("SELECT ?1, ?1", [4.into()])
            .await
            .unwrap();
        assert_eq!(twice, Some((4, 4)));
    });
}

/// OR-37: `execute` counts the changed rows, and `RETURNING` works with the `query` methods.
#[tokio::test]
async fn changed_rows_and_returning() {
    on_each!(|on| {
        let inserted = on
            .execute("INSERT INTO users (name) VALUES ('Ada'), ('Bob')", [])
            .await
            .unwrap();
        assert_eq!(inserted, 2);
        let delete = "DELETE FROM users WHERE name = ?";
        let update = "UPDATE users SET name = name || '!' WHERE name = ?";
        assert_eq!(on.execute(update, ["Bob".into()]).await.unwrap(), 1);
        assert_eq!(on.execute(update, ["Eve".into()]).await.unwrap(), 0);
        assert_eq!(on.execute(delete, ["Eve".into()]).await.unwrap(), 0);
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

        let returned: Option<i64> = on
            .query_one_tuple("INSERT INTO users (name) VALUES ('Cid') RETURNING id", [])
            .await
            .unwrap();
        assert!(returned.is_some_and(|id| id > 2), "{returned:?}");
        let all: Vec<Reversed> = on
            .query("DELETE FROM users RETURNING id, name", [])
            .await
            .unwrap();
        assert_eq!(all.len(), 3);
        let none: Vec<i64> = on
            .query_tuples("DELETE FROM users RETURNING id", [])
            .await
            .unwrap();
        assert!(none.is_empty());
    });
}

/// Routes that run into the errors of OR-38, on the database and in a transaction.
#[injectable]
impl ErrorsService {
    /// Takes the database.
    fn constructor(db: Db);

    /// Inserts a taken name with `execute`.
    pub async fn execute() -> Result<()> {
        let sql = "INSERT INTO users (name) VALUES ('Ada')";
        self.db.execute(sql, []).await?;
        self.db.execute(sql, []).await?;
        Ok(())
    }

    /// Inserts a taken name with `RETURNING`.
    pub async fn returning() -> Result<()> {
        let sql = "INSERT INTO users (name) VALUES ('Ada') RETURNING id";
        self.db.query_one_tuple::<i64>(sql, []).await?;
        self.db.query_one::<Number>(sql, []).await?;
        Ok(())
    }

    /// Does what [`execute`](Self::execute) does in a transaction.
    pub async fn execute_in_transaction() -> Result<()> {
        let sql = "INSERT INTO users (name) VALUES ('Ada')";
        self.db
            .transaction(async |tx| {
                tx.execute(sql, []).await?;
                tx.execute(sql, []).await?;
                Ok(())
            })
            .await
    }

    /// Does what [`returning`](Self::returning) does in a transaction.
    pub async fn returning_in_transaction() -> Result<()> {
        let sql = "INSERT INTO users (name) VALUES ('Ada') RETURNING id";
        self.db
            .transaction(async |tx| {
                tx.query_one_tuple::<i64>(sql, []).await?;
                tx.query_one::<Number>(sql, []).await?;
                Ok(())
            })
            .await
    }

    /// Reads a text as a number. The text is put together by the database, so it is in no statement.
    pub async fn wrong_type() -> Result<()> {
        self.db
            .query::<Number>("SELECT 'mar' || 'ker-7f3a' AS id", [])
            .await?;
        Ok(())
    }

    /// Does what [`wrong_type`](Self::wrong_type) does in a transaction.
    pub async fn wrong_type_in_transaction() -> Result<()> {
        self.db
            .transaction(async |tx| {
                tx.query_tuples::<i64>("SELECT 'mar' || 'ker-7f3a'", [])
                    .await?;
                Ok(())
            })
            .await
    }
}

/// The routes of the errors.
#[controller("errors")]
impl ErrorsController {
    /// Takes the service.
    fn constructor(errors: ErrorsService);

    /// A taken name with `execute`.
    #[get("execute")]
    pub async fn execute() -> Result<()> {
        self.errors.execute().await
    }

    /// A taken name with `RETURNING`.
    #[get("returning")]
    pub async fn returning() -> Result<()> {
        self.errors.returning().await
    }

    /// A taken name with `execute` in a transaction.
    #[get("tx-execute")]
    pub async fn execute_in_transaction() -> Result<()> {
        self.errors.execute_in_transaction().await
    }

    /// A taken name with `RETURNING` in a transaction.
    #[get("tx-returning")]
    pub async fn returning_in_transaction() -> Result<()> {
        self.errors.returning_in_transaction().await
    }

    /// A wrong type.
    #[get("type")]
    pub async fn wrong_type() -> Result<()> {
        self.errors.wrong_type().await
    }

    /// A wrong type in a transaction.
    #[get("tx-type")]
    pub async fn wrong_type_in_transaction() -> Result<()> {
        self.errors.wrong_type_in_transaction().await
    }
}

/// The application of the errors, with the filter.
#[module(
    imports = [OrmModule<MainDb>],
    controllers = [ErrorsController],
    providers = [ErrorsService, { provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct ErrorsModule;

/// Sends a `GET` to each path of `module` and expects `status` with the whole body of `message`.
async fn expect_answers<M: pravel::Module>(
    module: TestingModule<M>,
    paths: &[&str],
    status: StatusCode,
    message: &str,
) {
    let mut app = module.create_application();
    app.init().await.unwrap();
    for path in paths {
        let response = request(&app).get(path).send().await.unwrap();
        assert_eq!(response.status, status, "{path}");
        assert_eq!(
            response.json::<Json>().unwrap(),
            json!({ "statusCode": status.as_u16(), "message": message }),
            "{path}"
        );
    }
}

/// OR-38: a taken key is 409, with `execute` and with `RETURNING`. Each path gets a database of its own.
#[tokio::test]
async fn a_taken_key_is_a_conflict() {
    for path in ["execute", "returning", "tx-execute", "tx-returning"] {
        let module = Test::create_testing_module::<ErrorsModule>()
            .compile()
            .await
            .unwrap();
        let path = format!("/errors/{path}");
        expect_answers(module, &[&path], StatusCode::CONFLICT, "Already exists").await;
    }
}

/// OR-38: a wrong type is 500, and the value is in no log line.
#[tokio::test]
async fn a_wrong_type_is_not_logged() {
    capture_log();
    let module = Test::create_testing_module::<ErrorsModule>()
        .compile()
        .await
        .unwrap();
    expect_answers(
        module,
        &["/errors/type", "/errors/tx-type"],
        StatusCode::INTERNAL_SERVER_ERROR,
        "Internal server error",
    )
    .await;
    // The log was captured: the errors of both paths are in it.
    assert!(log().contains("decoding column \"id\""), "{}", log());
    assert!(log().contains("decoding column 0"), "{}", log());
    assert!(!log().contains("marker-7f3a"), "{}", log());
}

/// Routes that call each method on a database that is not connected.
#[controller("gone")]
impl GoneController {
    /// Takes the database.
    fn constructor(db: Db);

    /// Calls `query`.
    #[get("query")]
    pub async fn query() -> Result<()> {
        self.db.query::<Number>("SELECT 1 AS id", []).await?;
        Ok(())
    }

    /// Calls `query_one`.
    #[get("query-one")]
    pub async fn query_one() -> Result<()> {
        self.db.query_one::<Number>("SELECT 1 AS id", []).await?;
        Ok(())
    }

    /// Calls `query_tuples`.
    #[get("query-tuples")]
    pub async fn query_tuples() -> Result<()> {
        self.db.query_tuples::<i64>("SELECT 1", []).await?;
        Ok(())
    }

    /// Calls `query_one_tuple`.
    #[get("query-one-tuple")]
    pub async fn query_one_tuple() -> Result<()> {
        self.db.query_one_tuple::<i64>("SELECT 1", []).await?;
        Ok(())
    }

    /// Calls `execute`.
    #[get("execute")]
    pub async fn execute() -> Result<()> {
        self.db.execute("SELECT 1", []).await?;
        Ok(())
    }
}

/// The application of the lost connection.
#[module(
    imports = [OrmModule<MainDb>],
    controllers = [GoneController],
    providers = [{ provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct GoneModule;

/// OR-39: every method answers a `Disconnected` connection with an error and no panic, which is 503.
#[tokio::test]
async fn a_disconnected_database_is_unavailable() {
    let db: Arc<Db> = Arc::new(Database::from_connection(DatabaseConnection::default()));
    let errors = [
        db.query::<Number>("SELECT 1 AS id", []).await.map(drop),
        db.query_one::<Number>("SELECT 1 AS id", []).await.map(drop),
        db.query_tuples::<i64>("SELECT 1", []).await.map(drop),
        db.query_one_tuple::<i64>("SELECT 1", []).await.map(drop),
        db.execute("SELECT 1", []).await.map(drop),
    ];
    for result in errors {
        let error = result.unwrap_err();
        assert!(
            matches!(error.downcast_ref::<DbErr>(), Some(DbErr::Conn(_))),
            "{error:?}"
        );
    }

    let module = Test::create_testing_module::<GoneModule>()
        .override_provider::<Db>()
        .use_value(db)
        .compile()
        .await
        .unwrap();
    expect_answers(
        module,
        &[
            "/gone/query",
            "/gone/query-one",
            "/gone/query-tuples",
            "/gone/query-one-tuple",
            "/gone/execute",
        ],
        StatusCode::SERVICE_UNAVAILABLE,
        "Service Unavailable",
    )
    .await;
}

/// OR-40: a transaction sees its own changes, and they are gone after an error.
#[tokio::test]
async fn a_transaction_sees_and_undoes_its_changes() {
    let db = database().await;
    let failed = db
        .transaction(async |tx| {
            tx.execute("INSERT INTO users (name) VALUES ('Ada')", [])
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

/// Counts users and renames one, as a service of an application does.
#[injectable]
impl UsersService {
    /// Takes the database.
    fn constructor(db: Db);

    /// Inserts a user with `tx.execute` in a transaction and returns how many users `db.query` then finds.
    pub async fn add(name: String) -> Result<String> {
        self.db
            .transaction(async |tx| {
                tx.execute("INSERT INTO users (name) VALUES (?)", [name.into()])
                    .await
            })
            .await?;
        let users = self
            .db
            .query::<user::Model>("SELECT id, name FROM users WHERE id > ?", [0.into()])
            .await?;
        Ok(users.len().to_string())
    }
}

/// The route of the service.
#[controller("users")]
impl UsersController {
    /// Takes the service.
    fn constructor(users: UsersService);

    /// Adds a user.
    #[post(":name")]
    pub async fn add(name: String) -> Result<String> {
        self.users.add(name).await
    }
}

/// The application of the handler test.
#[module(
    imports = [OrmModule<MainDb>],
    controllers = [UsersController],
    providers = [UsersService],
)]
struct UsersModule;

/// Scenario 11: the futures of the new methods are `Send`, so they compile in a route and answer.
#[tokio::test]
async fn a_handler_runs_plain_sql() {
    let module = Test::create_testing_module::<UsersModule>()
        .compile()
        .await
        .unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    let response = request(&app).post("/users/Ada").send().await.unwrap();
    assert_eq!(response.status, StatusCode::CREATED);
    assert_eq!(response.text(), "1");
}

/// A text made at run time from a constant of the application, wrapped to say that somebody looked at it.
#[tokio::test]
async fn text_made_at_run_time() {
    const VISIBLE: &str = "name <> 'hidden'";
    on_each!(|on| {
        on.execute(
            "INSERT INTO users (name) VALUES (?), (?)",
            ["Ada".into(), "hidden".into()],
        )
        .await
        .unwrap();
        let names: Vec<String> = on
            .query_tuples(
                AssertSqlSafe(format!("SELECT name FROM users WHERE {VISIBLE}")),
                [],
            )
            .await
            .unwrap();
        assert_eq!(names, ["Ada"]);
    });
}

/// A mock fills a struct by name, and a tuple by the order of the alphabet of the names, on both targets.
#[tokio::test]
async fn a_mock_database() {
    let row = || BTreeMap::from([("name", "Ada".into()), ("id", 1_i64.into())]);
    let connection = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[row()]])
        .append_query_results([[row()]])
        .append_exec_results([MockExecResult {
            last_insert_id: 0,
            rows_affected: 3,
        }])
        .append_query_results([[row()]])
        .into_connection();
    let db: Db = Database::from_connection(connection);
    let by_name: Vec<Reversed> = db.query("SELECT name, id FROM users", []).await.unwrap();
    assert_eq!(by_name[0].name, "Ada");
    let by_position: Option<(i64, String)> = db
        .query_one_tuple("SELECT name, id FROM users", [])
        .await
        .unwrap();
    assert_eq!(by_position, Some((1, "Ada".to_owned())));
    let tx = db.begin().await.unwrap();
    assert_eq!(tx.execute("DELETE FROM users", []).await.unwrap(), 3);
    let in_transaction: Option<Reversed> = tx
        .query_one("SELECT name, id FROM users", [])
        .await
        .unwrap();
    assert_eq!(in_transaction.unwrap().id, 1);
    tx.commit().await.unwrap();
}

/// OR-29: the statement is made for the kind of database behind the connection, and the values travel beside it.
#[tokio::test]
async fn the_statement_is_for_the_backend_of_the_connection() {
    let connection = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[BTreeMap::from([("id", Parameter::from(1_i64))])]])
        .append_exec_results([MockExecResult {
            last_insert_id: 0,
            rows_affected: 1,
        }])
        .into_connection();
    let db: Db = Database::from_connection(connection);
    let select = "SELECT id FROM users WHERE name = $1";
    let delete = "DELETE FROM users WHERE id = $1";
    db.query_one::<Number>(select, ["x'; --".into()])
        .await
        .unwrap();
    let tx = db.begin().await.unwrap();
    tx.execute(delete, [7.into()]).await.unwrap();
    tx.commit().await.unwrap();

    let sent = db.connection().clone().into_transaction_log();
    let postgres = DbBackend::Postgres;
    assert_eq!(
        sent,
        [
            Sent::from_sql_and_values(postgres, select, ["x'; --".into()]),
            Sent::many([
                sea_orm::Statement::from_string(postgres, "BEGIN"),
                sea_orm::Statement::from_sql_and_values(postgres, delete, [7.into()]),
                sea_orm::Statement::from_string(postgres, "COMMIT"),
            ]),
        ]
    );
}

/// OR-40: a method of the database inside a transaction needs another connection, which one connection cannot give.
#[tokio::test]
async fn the_database_inside_a_transaction_waits_for_a_connection() {
    let options = OrmOptions::new("sqlite::memory:")
        .max_connections(1)
        .acquire_timeout(Duration::from_millis(100));
    let db: Db = Database::connect(&options).await.unwrap();
    let error = db
        .transaction(async |_tx| db.query_one_tuple::<i64>("SELECT 1", []).await)
        .await
        .unwrap_err();
    assert!(
        matches!(
            error.downcast_ref::<DbErr>(),
            Some(DbErr::ConnectionAcquire(_))
        ),
        "{error:?}"
    );
}

/// A `u64` above `i64::MAX` is an error and no panic, in every method, and one that fits is bound.
#[tokio::test]
async fn a_u64_that_does_not_fit() {
    let large = u64::MAX;
    let fits = i64::MAX.unsigned_abs();
    on_each!(|on| {
        let errors = [
            on.query::<Number>("SELECT ? AS id", [large.into()])
                .await
                .map(drop),
            on.query_one::<Number>("SELECT ? AS id", [large.into()])
                .await
                .map(drop),
            on.query_tuples::<i64>("SELECT ?", [large.into()])
                .await
                .map(drop),
            on.query_one_tuple::<i64>("SELECT ?", [(fits + 1).into()])
                .await
                .map(drop),
            on.execute("SELECT ?", [large.into()]).await.map(drop),
        ];
        for result in errors {
            let error = result.unwrap_err();
            assert!(
                matches!(
                    error.downcast_ref::<DbErr>(),
                    Some(DbErr::TryIntoErr { .. })
                ),
                "{error:?}"
            );
            assert!(!format!("{error} {error:?}").contains("9223372036854775808"));
            assert!(!format!("{error} {error:?}").contains(&large.to_string()));
        }
        let bound: Option<(i64, Option<i64>)> = on
            .query_one_tuple("SELECT ?, ?", [fits.into(), None::<u64>.into()])
            .await
            .unwrap();
        assert_eq!(bound, Some((i64::MAX, None)));
    });
}

/// SQLite takes no array, which is an error and no panic. The variant exists with the feature of PostgreSQL only.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn sqlite_takes_no_array() {
    on_each!(|on| {
        let error = on
            .execute("SELECT ?", [vec![41_417_i64].into()])
            .await
            .unwrap_err();
        assert!(is_type_error(&error), "{error:?}");
        assert!(!format!("{error:?}").contains("41417"), "{error:?}");
    });
}

/// A route that binds a number of the client.
#[controller("numbers")]
impl NumbersController {
    /// Takes the database.
    fn constructor(db: Db);

    /// Returns the number as the database read it.
    #[get(":id")]
    pub async fn show(id: u64) -> Result<String> {
        let found: Option<i64> = self.db.query_one_tuple("SELECT ?", [id.into()]).await?;
        Ok(format!("{found:?}"))
    }
}

/// The application of the numbers.
#[module(
    imports = [OrmModule<MainDb>],
    controllers = [NumbersController],
    providers = [{ provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct NumbersModule;

/// A number of a client that does not fit is 500 with the filter, and is in no log line of the filter.
#[tokio::test]
async fn a_number_that_does_not_fit_over_http() {
    capture_log();
    let module = Test::create_testing_module::<NumbersModule>()
        .compile()
        .await
        .unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    let fits = request(&app).get("/numbers/5").send().await.unwrap();
    assert_eq!(fits.text(), "Some(5)");
    let response = request(&app)
        .get("/numbers/18446744073709551615")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        response.json::<Json>().unwrap(),
        json!({ "statusCode": 500, "message": "Internal server error" })
    );
    assert!(
        log().contains("Error converting `u64` into `i64`"),
        "{}",
        log()
    );
    assert!(!log().contains("18446744073709551615"), "{}", log());
}
