//! RP-X6: other dependencies. The class exists all the same, so a module has no second error.

use pravel::{ModuleOptions, prelude::*};
use pravel_orm::{OrmModule, OrmOptions, prelude::*};

/// One user.
#[entity("users")]
pub struct User {
    #[primary_key]
    pub id: i64,
    pub active: bool,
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

/// Something else.
#[injectable]
pub struct Cache;

/// Lists a dependency.
#[repository(User, MainDb)]
impl Users {
    fn constructor(cache: Cache);

    /// Returns all users. Compiles.
    pub async fn all() -> Result<Vec<User>> {
        self.find_all().await
    }
}

/// Creates itself.
#[repository(User, MainDb)]
impl Notes {
    /// Creates it.
    pub fn new(cache: Arc<Cache>) -> Self {
        Self { cache }
    }
}

/// Takes the class, which exists.
#[injectable]
impl Service {
    fn constructor(users: Users, notes: Notes);
}

/// Provides both.
#[module(imports = [OrmModule<MainDb>], providers = [Users, Notes, Cache, Service])]
struct AppModule;

/// Is never reached.
fn main() {}
