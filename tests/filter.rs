//! The answers of `OrmExceptionFilter` over HTTP and for messages (OR-16 to OR-22).

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Accounts, Db, MainDb, Users, account, capture_log, log, named, user};
use pravel::prelude::*;
use pravel_orm::{OrmExceptionFilter, OrmModule, sea_orm, sqlx};
use pravel_testing::{Test, TestingModule, request};
use sea_orm::{ConnectionTrait, DbErr, IntoActiveModel, Set};
use serde_json::{Value, json};

/// Routes that each run into one error of the database.
#[controller("errors")]
impl ErrorsController {
    /// Takes the repositories and the database.
    fn constructor(users: Users, accounts: Accounts, db: Db);

    /// Inserts a taken name.
    #[get("unique/:name")]
    pub async fn unique(name: String) -> Result<()> {
        self.users.insert(named(&name)).await?;
        self.users.insert(named(&name)).await?;
        Ok(())
    }

    /// Inserts an account of a user that is not there.
    #[get("foreign-key")]
    pub async fn foreign_key() -> Result<()> {
        let account = account::ActiveModel {
            user_id: Set(99),
            ..Default::default()
        };
        self.accounts.insert(account).await?;
        Ok(())
    }

    /// Updates a row that is not there.
    #[get("update-missing")]
    pub async fn update_missing() -> Result<()> {
        let mut user = user::Model {
            id: 99,
            name: "nobody".to_owned(),
        }
        .into_active_model();
        user.name = Set("somebody".to_owned());
        self.users.update(user).await?;
        Ok(())
    }

    /// Fails as SeaORM does when it cannot find a row.
    #[get("record-not-found")]
    pub async fn record_not_found() -> Result<()> {
        Err(DbErr::RecordNotFound("secret-table".to_owned()).into())
    }

    /// Asks for one row of none with plain SQL.
    #[get("row-not-found")]
    pub async fn row_not_found() -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT id FROM users WHERE id = 99")
            .fetch_one(self.db.sqlite_pool()?)
            .await?)
    }

    /// Inserts a taken name with plain SQL.
    #[get("sqlx-unique/:name")]
    pub async fn sqlx_unique(name: String) -> Result<()> {
        for _ in 0..2 {
            sqlx::query("INSERT INTO users (name) VALUES (?)")
                .bind(&name)
                .execute(self.db.sqlite_pool()?)
                .await?;
        }
        Ok(())
    }

    /// Runs a statement that is not SQL.
    #[get("syntax")]
    pub async fn syntax() -> Result<()> {
        self.db
            .connection()
            .execute_unprepared("SELEC secret-column")
            .await?;
        Ok(())
    }

    /// Closes the pool and queries it through SeaORM.
    #[get("closed")]
    pub async fn closed() -> Result<u64> {
        self.db.connection().close_by_ref().await?;
        self.users.count().await
    }

    /// Closes the pool and queries it with plain SQL.
    #[get("closed-sqlx")]
    pub async fn closed_sqlx() -> Result<i64> {
        let pool = self.db.sqlite_pool()?;
        pool.close().await;
        Ok(sqlx::query_scalar("SELECT 1").fetch_one(pool).await?)
    }

    /// Fails with something that is not of the database.
    #[get("other")]
    pub async fn other() -> Result<()> {
        Err(NotFoundException::new("No such page").into())
    }
}

/// The same errors for messages.
#[injectable]
impl ErrorsHandler {
    /// Takes the repository of the users.
    fn constructor(users: Users);
}

#[controller]
impl ErrorsHandler {
    /// Inserts a taken name.
    #[message_pattern("unique")]
    pub async fn unique() -> Result<()> {
        self.users.insert(named("Ada")).await?;
        self.users.insert(named("Ada")).await?;
        Ok(())
    }
}

/// The application with the filter.
#[module(
    imports = [OrmModule<MainDb>],
    controllers = [ErrorsController, ErrorsHandler],
    providers = [Users, Accounts, { provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct AppModule;

/// Creates the modules of the application.
async fn module() -> TestingModule<AppModule> {
    Test::create_testing_module::<AppModule>()
        .compile()
        .await
        .unwrap()
}

/// Sends `GET /errors/<path>` to a new application and returns the status and the body.
async fn get(path: &str) -> (StatusCode, Value) {
    let mut app = module().await.create_application();
    app.init().await.unwrap();
    let response = request(&app)
        .get(&format!("/errors/{path}"))
        .send()
        .await
        .unwrap();
    (response.status, response.json().unwrap())
}

/// Returns the answer with `status` and `message`, as the filter writes it.
fn answer(status: StatusCode, message: &str) -> (StatusCode, Value) {
    (
        status,
        json!({ "statusCode": status.as_u16(), "message": message }),
    )
}

/// OR-16: a unique violation is 409, through SeaORM and through sqlx. OR-21: the value is not logged.
#[tokio::test]
async fn a_unique_violation_is_a_conflict() {
    capture_log();
    let expected = answer(StatusCode::CONFLICT, "Already exists");
    assert_eq!(get("unique/value-of-the-row").await, expected);
    assert_eq!(get("sqlx-unique/value-of-the-row").await, expected);
    let log = log();
    assert!(
        !log.lines()
            .any(|line| line.contains("pravel_orm") && line.contains("value-of-the-row")),
        "{log}"
    );
}

/// OR-17: a foreign key violation is 409.
#[tokio::test]
async fn a_foreign_key_violation_is_a_conflict() {
    assert_eq!(
        get("foreign-key").await,
        answer(StatusCode::CONFLICT, "Conflicts with related data")
    );
}

/// OR-18: a row that is not there is 404.
#[tokio::test]
async fn a_missing_row_is_not_found() {
    let expected = answer(StatusCode::NOT_FOUND, "Not Found");
    for path in ["update-missing", "record-not-found", "row-not-found"] {
        assert_eq!(get(path).await, expected, "{path}");
    }
}

/// OR-19: a closed pool is 503, logged at warn, through SeaORM and through sqlx.
#[tokio::test]
async fn a_closed_pool_is_unavailable() {
    capture_log();
    let expected = answer(StatusCode::SERVICE_UNAVAILABLE, "Service Unavailable");
    assert_eq!(get("closed").await, expected);
    assert_eq!(get("closed-sqlx").await, expected);
    let log = log();
    let warnings = log
        .lines()
        .filter(|line| line.contains("WARN") && line.contains("the database cannot be reached: "))
        .count();
    assert_eq!(warnings, 2, "{log}");
}

/// OR-20: anything else is 500 with no text of the database, which the log has.
#[tokio::test]
async fn anything_else_is_an_internal_error() {
    capture_log();
    assert_eq!(
        get("syntax").await,
        answer(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
    );
    let log = log();
    assert!(
        log.lines()
            .any(|line| line.contains("ERROR") && line.contains("database error: ")),
        "{log}"
    );
}

/// An exception that is not of the database is left to the core.
#[tokio::test]
async fn other_exceptions_are_not_matched() {
    let (status, body) = get("other").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["message"], "No such page");
}

/// OR-22: a message gets an `RpcException` with the same text.
#[tokio::test]
async fn a_message_gets_the_same_text() {
    let service = module().await.start_microservice().await.unwrap();
    let client = service.client::<()>();
    let error = client.send::<()>("unique", ()).await.unwrap_err();
    assert!(
        matches!(&error, pravel::ClientError::Remote(exception) if exception.to_string() == "Already exists"),
        "{error:?}"
    );
    service.close().await.unwrap();
}
