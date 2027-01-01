//! HK-X11: a lifecycle hook in the block of a repository. The class exists all the same.

use pravel::{ModuleOptions, prelude::*};
use pravel_orm::{OrmOptions, prelude::*};

/// One user.
#[entity("users")]
pub struct User {
    #[primary_key]
    pub id: i64,
}

/// Names the database.
pub struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(OrmOptions::new("sqlite::memory:"))
    }
}

/// Runs a query at the start.
#[repository(User, MainDb)]
impl UsersRepository {
    /// Would run for each transaction.
    async fn on_module_init() -> Result<()> {
        self.find_all().await.map(drop)
    }

    /// Returns all users. Compiles.
    pub async fn all() -> Result<Vec<User>> {
        self.find_all().await
    }
}

/// Takes the class, which exists.
#[injectable]
impl Service {
    fn constructor(users: UsersRepository);
}

/// Does nothing.
fn main() {}
