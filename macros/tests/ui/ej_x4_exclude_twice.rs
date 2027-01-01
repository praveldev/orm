//! Attributes and words that have no effect on a row that is not written.

use pravel_orm::prelude::*;

/// Is excluded as a whole.
#[entity("users", camel_case)]
#[exclude]
struct User {
    #[primary_key]
    id: i64,
    #[exclude]
    password_hash: String,
    #[expose(name = "label")]
    name: String,
}

/// Has arguments.
#[entity("teams")]
#[exclude(name)]
struct Team {
    #[primary_key]
    id: i64,
    name: String,
}

/// Is written by another macro.
#[entity("notes", camel_case)]
#[exclude]
#[pravel::interface]
struct Note {
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
