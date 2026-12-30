//! RP-X2: the marker of the database is missing.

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

/// Has the row only.
#[repository(User)]
impl Users {}

/// Has the option in its place.
#[repository(User, soft_delete)]
impl Notes {}

/// Is never reached.
fn main() {}
