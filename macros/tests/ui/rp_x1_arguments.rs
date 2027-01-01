//! RP-X1: wrong arguments. The class exists all the same, so a module and a constructor have no second error.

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

/// Has no arguments.
#[repository]
impl Users {
    /// Is not compiled.
    pub async fn all() -> Result<Vec<User>> {
        self.find_all().await
    }
}

/// Has a word that does not exist.
#[repository(User, MainDb, deleted)]
impl Notes {}

/// Has too many.
#[repository(User, MainDb, soft_delete, soft_delete)]
impl TooMany {}

/// Has the option first.
#[repository(soft_delete, User, MainDb)]
impl First {}

/// Is no list of types.
#[repository(entity = User, MainDb)]
impl Named {}

/// Takes the class, which exists.
#[injectable]
impl Service {
    fn constructor(users: Users, notes: Notes);
}

/// Provides both.
#[module(imports = [OrmModule<MainDb>], providers = [Users, Notes, Service])]
struct AppModule;

/// Is never reached.
fn main() {}
