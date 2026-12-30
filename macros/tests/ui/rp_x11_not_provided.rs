//! RP-X11: the class is not in `providers`, and the module of the database is not imported.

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

/// The users.
#[repository(User, MainDb)]
impl Users {}

/// Takes the class.
#[injectable]
impl Service {
    fn constructor(users: Users);
}

/// Does not list it.
#[module(imports = [OrmModule<MainDb>], providers = [Service])]
struct WithoutClass;

/// Has no database.
#[module(providers = [Users])]
struct WithoutDatabase;

/// Is never reached.
fn main() {}
