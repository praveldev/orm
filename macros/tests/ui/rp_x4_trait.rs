//! RP-X4: the implementation of a trait.

use pravel::prelude::*;
use pravel_orm::prelude::*;

/// One user.
#[entity("users")]
pub struct User {
    #[primary_key]
    pub id: i64,
    pub active: bool,
}

/// Names the database.
pub struct MainDb;

/// The users.
#[repository(User, MainDb)]
impl Users {}

#[repository(User, MainDb)]
impl OnModuleInit for Users {
    /// Does nothing.
    async fn on_module_init(&self) -> Result<()> {
        Ok(())
    }
}

/// Is never reached.
fn main() {}
