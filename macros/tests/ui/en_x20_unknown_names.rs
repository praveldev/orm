//! EN-X20: a column and an action that do not exist.

use pravel_orm::prelude::*;

/// The other table.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Has two typing errors.
#[entity("notes")]
struct Note {
    #[primary_key]
    id: i64,
    #[belongs_to(User, to = idd, on_delete = CASCADE)]
    user_id: i64,
}

/// Does nothing.
fn main() {}
