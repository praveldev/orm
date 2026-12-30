//! RP-X15: a method with the one name that is taken.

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
impl Users {
    /// Is written by the macro.
    pub fn with_transaction(&self) {}
}

/// Is never reached.
fn main() {}
