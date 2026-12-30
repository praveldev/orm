//! RP-X3: a struct, and another item.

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

/// Is a struct.
#[repository(User, MainDb)]
pub struct Users;

/// Is a function.
#[repository(User, MainDb)]
fn users() {}

/// Is never reached.
fn main() {}
