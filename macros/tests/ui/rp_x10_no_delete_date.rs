//! RP-X10: `soft_delete` for a table without a delete date.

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
#[repository(User, MainDb, soft_delete)]
impl Users {}

/// Is never reached.
fn main() {}
