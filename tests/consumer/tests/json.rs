//! EJ1, EJ3 and EJ9: an application without serde and schemars in its manifest answers with rows.

use pravel::Value;
use pravel::{ModuleOptions, prelude::*};
use pravel_orm::{OrmModule, OrmOptions, prelude::*};
use pravel_testing::{Test, request};

/// A hash that no answer may show. It is not written as JSON.
#[derive(Clone, Debug, PartialEq, Eq, DeriveValueType)]
struct PasswordHash(pub String);

/// An account.
#[entity("accounts", camel_case)]
struct Account {
    #[primary_key]
    id: i64,
    first_name: String,
    #[exclude]
    password_hash: PasswordHash,
    created_at: ChronoDateTimeUtc,
}

/// Names the database.
struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with one account.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(
            OrmOptions::new("sqlite::memory:").migrations_run(|db| async move {
                for statement in [
                    "CREATE TABLE accounts (id INTEGER PRIMARY KEY, first_name TEXT NOT NULL, \
                     password_hash TEXT NOT NULL, created_at TEXT NOT NULL)",
                    "INSERT INTO accounts VALUES (1, 'Ada', 'secret', '2026-01-02T03:04:05+00:00')",
                ] {
                    db.execute_unprepared(statement).await?;
                }
                Ok(())
            }),
        )
    }
}

/// Answers with rows.
#[injectable]
impl AccountsController {
    pub(self) fn constructor(accounts: pravel_orm::Repository<Account, MainDb>);
}

#[controller("accounts")]
impl AccountsController {
    /// Returns one account.
    #[get("first")]
    pub async fn first() -> Result<Account> {
        self.accounts.find_one_or_fail(account::Id.eq(1)).await
    }

    /// Returns every account.
    #[get]
    pub async fn all() -> Result<Vec<Account>> {
        self.accounts.find_all().await
    }
}

/// The application.
#[module(
    imports = [OrmModule<MainDb>],
    controllers = [AccountsController],
    providers = [pravel_orm::Repository<Account, MainDb>],
    exports = [pravel_orm::Repository<Account, MainDb>],
)]
struct AppModule;

/// A handler returns a row and a list, without the excluded field, and the column is read as before.
#[tokio::test]
async fn rows_are_answers() -> Result<()> {
    let module = Test::create_testing_module::<AppModule>().compile().await?;
    let mut app = module.create_application();
    app.init().await?;
    let row = json!({ "id": 1, "firstName": "Ada", "createdAt": "2026-01-02T03:04:05Z" });
    let first = request(&app).get("/accounts/first").send().await?;
    assert_eq!(first.json::<Value>()?, row);
    let all = request(&app).get("/accounts").send().await?;
    assert_eq!(all.json::<Value>()?, json!([row]));
    let stored = app.get::<pravel_orm::Repository<Account, MainDb>>();
    assert_eq!(
        stored
            .find_all()
            .await?
            .first()
            .map(|one| one.password_hash.clone()),
        Some(PasswordHash("secret".to_owned()))
    );
    Ok(())
}
