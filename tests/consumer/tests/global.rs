//! GL11: a module of the application makes `OrmModule` global, so that no feature module imports the database.

use pravel::{ModuleOptions, prelude::*};
use pravel_orm::{Database, OrmModule, OrmOptions, Repository, prelude::*};

/// One user.
#[entity("users")]
pub struct User {
    /// The key.
    #[primary_key]
    pub id: i64,
    /// The name.
    pub name: String,
}

/// Names the database.
pub struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with the table.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(
            OrmOptions::new("sqlite::memory:").migrations_run(|db| async move {
                db.execute_unprepared(
                    "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)",
                )
                .await?;
                Ok(())
            }),
        )
    }
}

/// The database and the repository of the users, for every module.
#[global]
#[module(
    imports = [OrmModule<MainDb>],
    providers = [Repository<User, MainDb>],
    exports = [Database<MainDb>, Repository<User, MainDb>],
)]
pub struct DatabaseModule;

/// Injects what the global module exports.
#[injectable]
impl UsersService {
    fn constructor(users: Repository<User, MainDb>, db: Database<MainDb>);

    /// Adds a user in a transaction, and returns how many there are. Fails when the database does.
    pub async fn register(&self, name: &str) -> Result<u64> {
        let row = user::ActiveModel {
            name: Set(name.to_owned()),
            ..Default::default()
        };
        self.db
            .transaction(async |tx| self.users.with_transaction(tx).insert(row).await)
            .await?;
        self.users.count().await
    }
}

/// Imports nothing for the database.
#[module(providers = [UsersService], exports = [UsersService])]
pub struct UsersModule;

/// Lists the global module once.
#[module(imports = [DatabaseModule, UsersModule], exports = [UsersService])]
pub struct AppModule;

/// GL11: the feature module injects the database and a repository of the global one.
#[tokio::test]
async fn a_global_module_shares_the_database() -> Result<()> {
    let app = Factory::create_application_context::<AppModule>().await?;
    let users = app.get::<UsersService>();
    assert_eq!(users.register("Ada").await?, 1);
    assert_eq!(users.register("Bob").await?, 2);
    Ok(())
}
