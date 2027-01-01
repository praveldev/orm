//! Entities, a database in memory and a log, shared by the tests.

// Each test binary uses its own part of this module, and clippy allows `unwrap` in test functions only.
#![allow(dead_code, clippy::unwrap_used)]

use std::{
    io,
    sync::{Arc, Mutex, Once, PoisonError},
};

use pravel::ModuleOptions;
use pravel::prelude::*;
use pravel_orm::{Database, OrmOptions, Repository};
use sea_orm::ConnectionTrait;
use tracing_subscriber::fmt::MakeWriter;

/// The users: a generated key and a unique name.
pub mod user {
    use sea_orm::entity::prelude::*;

    /// One user.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "users")]
    pub struct Model {
        /// The key, chosen by the database.
        #[sea_orm(primary_key)]
        pub id: i64,
        /// The name, unique.
        pub name: String,
    }

    /// No relations are declared.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// The accounts, which point at a user.
pub mod account {
    use sea_orm::entity::prelude::*;

    /// One account.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "accounts")]
    pub struct Model {
        /// The key, chosen by the database.
        #[sea_orm(primary_key)]
        pub id: i64,
        /// The user, a foreign key.
        pub user_id: i64,
    }

    /// No relations are declared.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Memberships, with a key of two columns.
pub mod membership {
    use sea_orm::entity::prelude::*;

    /// One membership.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "memberships")]
    pub struct Model {
        /// The group, the first part of the key.
        #[sea_orm(primary_key, auto_increment = false)]
        pub group_id: i64,
        /// The user, the second part of the key.
        #[sea_orm(primary_key, auto_increment = false)]
        pub user_id: i64,
        /// What the user is in the group.
        pub role: String,
    }

    /// No relations are declared.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Products, with columns of several types and a hook that counts.
pub mod product {
    use std::cell::Cell;

    use sea_orm::entity::prelude::{async_trait, *};

    thread_local! {
        /// How often `before_save` ran on this thread; a test of `tokio::test` stays on one.
        pub static SAVES: Cell<u32> = const { Cell::new(0) };
    }

    /// One product.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "products")]
    pub struct Model {
        /// The key, chosen by the database unless it is given.
        #[sea_orm(primary_key)]
        pub id: i64,
        /// The name, unique.
        pub name: String,
        /// A 64-bit number.
        pub stock: i64,
        /// A 32-bit number.
        pub grade: i32,
        /// A number that may be missing.
        pub ratio: Option<f64>,
    }

    /// No relations are declared.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    #[async_trait::async_trait]
    impl ActiveModelBehavior for ActiveModel {
        /// Counts the call. Never fails.
        async fn before_save<C: ConnectionTrait>(
            self,
            _db: &C,
            _insert: bool,
        ) -> Result<Self, DbErr> {
            SAVES.set(SAVES.get() + 1);
            Ok(self)
        }
    }
}

/// The tables in SQLite.
pub const SCHEMA: [&str; 4] = [
    "CREATE TABLE products (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE, \
     stock INTEGER NOT NULL DEFAULT 0, grade INTEGER NOT NULL DEFAULT 1, ratio DOUBLE PRECISION)",
    "CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE)",
    "CREATE TABLE accounts (id INTEGER PRIMARY KEY AUTOINCREMENT, \
     user_id INTEGER NOT NULL REFERENCES users (id))",
    "CREATE TABLE memberships (group_id INTEGER NOT NULL, user_id INTEGER NOT NULL, \
     role TEXT NOT NULL, PRIMARY KEY (group_id, user_id))",
];

/// The marker of the database of the tests.
pub struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with the tables.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(memory_options())
    }
}

/// The repository of the products.
pub type Products = Repository<product::Entity, MainDb>;

/// Returns a new product with `name` and `stock`; the other columns get their defaults.
pub fn item(name: &str, stock: i64) -> product::ActiveModel {
    product::ActiveModel {
        name: sea_orm::Set(name.to_owned()),
        stock: sea_orm::Set(stock),
        ..Default::default()
    }
}

/// The database of the tests.
pub type Db = Database<MainDb>;

/// The repository of the users.
pub type Users = Repository<user::Entity, MainDb>;

/// The repository of the accounts.
pub type Accounts = Repository<account::Entity, MainDb>;

/// Returns options for a database in memory with the tables.
pub fn memory_options() -> OrmOptions {
    OrmOptions::new("sqlite::memory:").migrations_run(|db| async move {
        for statement in SCHEMA {
            db.execute_unprepared(statement).await?;
        }
        Ok(())
    })
}

/// Connects to a new database in memory with the tables.
pub async fn database() -> Arc<Db> {
    Arc::new(Database::connect(&memory_options()).await.unwrap())
}

/// Returns a new user with `name`, ready to insert.
pub fn named(name: &str) -> user::ActiveModel {
    user::ActiveModel {
        name: sea_orm::Set(name.to_owned()),
        ..Default::default()
    }
}

/// Returns the names of all users, in the order of their keys.
pub async fn names(db: &Db) -> Vec<String> {
    let mut users = db.repository::<user::Entity>().find_all().await.unwrap();
    users.sort_by_key(|user| user.id);
    users.into_iter().map(|user| user.name).collect()
}

/// Everything the test binary logged, one line for each event.
static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Writes log lines into [`LOG`].
struct Sink;

impl io::Write for Sink {
    /// Appends the bytes.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    /// Does nothing: the bytes are kept already.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Sink {
    type Writer = Sink;

    /// Returns a writer into the log.
    fn make_writer(&'a self) -> Sink {
        Sink
    }
}

/// Starts keeping what is logged, on every thread, at every level. Call it first in a test that reads [`log`].
pub fn capture_log() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(Sink)
            .init();
    });
}

/// Returns everything logged so far by all tests of the binary.
pub fn log() -> String {
    String::from_utf8_lossy(&LOG.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
}

/// A folder of its own in the temporary directory, removed when dropped.
pub struct Folder(pub std::path::PathBuf);

impl Folder {
    /// Names a folder for one test and creates it.
    pub fn new(test: &str) -> Self {
        let folder = Self::missing(test);
        std::fs::create_dir_all(&folder.0).unwrap();
        folder
    }

    /// Names a folder for one test without creating it.
    pub fn missing(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!("pravel-orm-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }

    /// Returns the URL of a database file in the folder, created when it is not there.
    pub fn url(&self, file: &str) -> String {
        // A URL has `/` on Windows too.
        let path = self.0.join(file).to_str().unwrap().replace('\\', "/");
        format!("sqlite://{path}?mode=rwc")
    }
}

impl Drop for Folder {
    /// Removes the folder with what is in it.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Creates the tables of [`SCHEMA`] in a database that has none.
pub async fn create_tables(db: &Db) {
    for statement in SCHEMA {
        db.connection().execute_unprepared(statement).await.unwrap();
    }
}
