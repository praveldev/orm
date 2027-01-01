//! What the tests against a real PostgreSQL or MySQL server share. All of them are ignored: run them with
//! `--ignored` and the URL in `DATABASE_URL` or `MYSQL_URL`. They drop and create the tables `users` and `accounts`.

use std::{sync::Arc, time::Duration};

use pravel::ModuleOptions;
use pravel::prelude::*;
use pravel_orm::{Database, OrmExceptionFilter, OrmModule, OrmOptions, Repository, sea_orm};
use pravel_testing::{Test, request};
use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, IntoActiveModel, Set};
use serde_json::{Value, json};
use tokio::sync::{Mutex, oneshot};

use crate::common::{self, account, named, user};

/// The tests of one binary share the tables, so they run one after the other.
static TABLES: Mutex<()> = Mutex::const_new(());

/// The database named by the environment variable of the test binary.
pub struct ServerDb;

impl ModuleOptions for ServerDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns the options of the server of the environment.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(OrmOptions::new(url()).retry_attempts(1))
    }
}

/// The URL of the server, set by whoever runs the ignored tests.
static URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Returns the URL that the test read from the environment.
pub fn url() -> String {
    URL.get().cloned().unwrap_or_default()
}

/// Reads the URL from `variable`, connects, and makes empty tables with the statements of `schema`.
pub async fn fresh(
    variable: &str,
    schema: &[&str],
) -> (
    tokio::sync::MutexGuard<'static, ()>,
    Arc<Database<ServerDb>>,
) {
    let guard = TABLES.lock().await;
    let _ = URL.set(std::env::var(variable).unwrap());
    let db: Arc<Database<ServerDb>> = Arc::new(
        Database::connect(&OrmOptions::new(url()).retry_attempts(1))
            .await
            .unwrap(),
    );
    for statement in [
        "DROP TABLE IF EXISTS accounts",
        "DROP TABLE IF EXISTS users",
    ]
    .iter()
    .chain(schema)
    {
        db.connection().execute_unprepared(statement).await.unwrap();
    }
    (guard, db)
}

/// Returns how many users there are.
async fn count(db: &Database<ServerDb>) -> u64 {
    db.repository::<user::Entity>().count().await.unwrap()
}

/// Runs every method of a repository, with hits and misses.
pub async fn repository_methods(db: Arc<Database<ServerDb>>) {
    let users: Repository<user::Entity, ServerDb> = db.repository();
    let name = |name: &str| user::Column::Name.eq(name);
    assert!(users.find_all().await.unwrap().is_empty());
    let ada = users.insert(named("Ada")).await.unwrap();
    let bob = users.insert(named("Bob")).await.unwrap();
    assert_eq!(users.find_all().await.unwrap().len(), 2);
    assert_eq!(
        users.find(name("Bob")).await.unwrap(),
        std::slice::from_ref(&bob)
    );
    assert_eq!(users.find_one(name("Eve")).await.unwrap(), None);
    assert_eq!(
        users.find_one_by_id(ada.id).await.unwrap(),
        Some(ada.clone())
    );
    assert_eq!(users.count().await.unwrap(), 2);
    assert_eq!(users.count_by(name("Ada")).await.unwrap(), 1);
    let mut changed = ada.clone().into_active_model();
    changed.name = Set("Eve".to_owned());
    assert_eq!(users.update(changed).await.unwrap().name, "Eve");
    let missing = user::ActiveModel {
        id: Set(bob.id + 100),
        name: Set("nobody".to_owned()),
    };
    assert!(users.update(missing).await.is_err());
    assert!(users.delete_by_id(ada.id).await.unwrap());
    assert!(!users.delete_by_id(ada.id).await.unwrap());
    assert_eq!(users.delete_by(name("Bob")).await.unwrap(), 1);
    assert_eq!(count(&db).await, 0);
}

/// OR-10 and OR-11: commit, an error and a dropped future.
pub async fn transactions(db: Arc<Database<ServerDb>>) {
    db.transaction(async |tx| {
        let users: Repository<user::Entity, ServerDb> = db.repository();
        users.with_transaction(tx).insert(named("kept")).await
    })
    .await
    .unwrap();
    let failed = db
        .transaction(async |tx| {
            let users: Repository<user::Entity, ServerDb> = db.repository();
            users.with_transaction(tx).insert(named("undone")).await?;
            users.with_transaction(tx).insert(named("kept")).await
        })
        .await;
    assert!(failed.is_err());
    assert_eq!(count(&db).await, 1);

    let (inserted, wait_for_insert) = oneshot::channel();
    let task = tokio::spawn({
        let db = db.clone();
        async move {
            db.transaction(async |tx| {
                let users: Repository<user::Entity, ServerDb> = db.repository();
                users.with_transaction(tx).insert(named("dropped")).await?;
                let _ = inserted.send(());
                std::future::pending::<()>().await;
                Ok(())
            })
            .await
        }
    });
    wait_for_insert.await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(count(&db).await, 1);
}

/// OR-11: the client leaves while its transaction waits for a locked row. Returns after the row is free again;
/// the caller checks that no transaction stays open.
pub async fn leave_while_a_row_is_locked(db: Arc<Database<ServerDb>>) {
    let users: Repository<user::Entity, ServerDb> = db.repository();
    let ada = users.insert(named("Ada")).await.unwrap();
    let rename = |name: &str| {
        let mut user = ada.clone().into_active_model();
        user.name = Set(name.to_owned());
        user
    };
    let holder = db.begin().await.unwrap();
    users
        .with_transaction(&holder)
        .update(rename("holder"))
        .await
        .unwrap();

    let waiting = tokio::spawn({
        let db = db.clone();
        let user = rename("leaver");
        async move {
            db.transaction(async |tx| {
                let users: Repository<user::Entity, ServerDb> = db.repository();
                users.with_transaction(tx).update(user).await
            })
            .await
        }
    });
    // Long enough for the statement to reach the server and wait there.
    tokio::time::sleep(Duration::from_millis(500)).await;
    waiting.abort();
    assert!(waiting.await.unwrap_err().is_cancelled());
    holder.commit().await.unwrap();

    // Waits for the lock the dropped transaction may still hold, so this ends only when it was rolled back.
    users.update(rename("after")).await.unwrap();
    assert_eq!(
        users.find_one_by_id(ada.id).await.unwrap().unwrap().name,
        "after"
    );
}

/// Routes that run into the errors of OR-16 to OR-18.
#[injectable]
impl ErrorsController {
    pub(self) fn constructor(db: Database<ServerDb>);
}

#[controller("errors")]
impl ErrorsController {
    /// Inserts a taken name.
    #[get("unique")]
    pub async fn unique() -> Result<()> {
        let users: Repository<user::Entity, ServerDb> = self.db.repository();
        users.insert(named("Ada")).await?;
        users.insert(named("Ada")).await?;
        Ok(())
    }

    /// Inserts an account of a user that is not there.
    #[get("foreign-key")]
    pub async fn foreign_key() -> Result<()> {
        let account = account::ActiveModel {
            user_id: Set(999),
            ..Default::default()
        };
        self.db
            .repository::<account::Entity>()
            .insert(account)
            .await?;
        Ok(())
    }

    /// Updates a row that is not there.
    #[get("missing")]
    pub async fn missing() -> Result<()> {
        let user = user::ActiveModel {
            id: Set(999),
            name: Set("nobody".to_owned()),
        };
        self.db.repository::<user::Entity>().update(user).await?;
        Err(DbErr::Custom("the update found a row".to_owned()).into())
    }
}

/// The application with the filter.
#[module(
    imports = [OrmModule<ServerDb>],
    controllers = [ErrorsController],
    providers = [{ provide: APP_FILTER, use_class: OrmExceptionFilter }],
)]
struct ErrorsModule;

/// OR-16 to OR-18 with the errors of this server.
pub async fn answers() {
    let module = Test::create_testing_module::<ErrorsModule>()
        .compile()
        .await
        .unwrap();
    let mut app = module.create_application();
    app.init().await.unwrap();
    for (path, status, message) in [
        ("unique", StatusCode::CONFLICT, "Already exists"),
        (
            "foreign-key",
            StatusCode::CONFLICT,
            "Conflicts with related data",
        ),
        ("missing", StatusCode::NOT_FOUND, "Not Found"),
    ] {
        let response = request(&app)
            .get(&format!("/errors/{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status, status, "{path}");
        assert_eq!(
            response.json::<Value>().unwrap(),
            json!({ "statusCode": status.as_u16(), "message": message }),
            "{path}"
        );
    }
}

/// A wrong password: the reason is in the log, the password is not.
pub async fn a_wrong_password() {
    common::capture_log();
    let (scheme, rest) = url()
        .split_once("://")
        .map(|(scheme, rest)| (scheme.to_owned(), rest.to_owned()))
        .unwrap();
    let (credentials, host) = rest.rsplit_once('@').unwrap();
    let user = credentials.split(':').next().unwrap();
    let options = OrmOptions::new(format!("{scheme}://{user}:s3cret-marker@{host}"))
        .retry_attempts(2)
        .retry_delay(Duration::from_millis(1));
    let error = Database::<ServerDb>::connect(&options).await.unwrap_err();
    let text = format!("{error} {error:?}");
    let log = common::log();
    assert!(!text.contains("s3cret-marker"), "{text}");
    assert!(!log.contains("s3cret-marker"), "{log}");
    assert!(
        log.contains("Unable to connect to the database `ServerDb`: "),
        "{log}"
    );
}
