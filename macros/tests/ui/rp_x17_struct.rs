//! RP-X17: the struct is written too.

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
pub struct Users;

/// The users.
#[repository(User, MainDb)]
impl Users {}

/// Is never reached.
fn main() {}
