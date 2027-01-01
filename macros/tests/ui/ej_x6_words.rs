//! EN-X4: words that `#[entity]` does not have, and one that is written twice.

use pravel_orm::prelude::*;

/// Is another case.
#[entity("users", snake_case)]
struct User {
    #[primary_key]
    id: i64,
}

/// Has the word twice.
#[entity("teams", camel_case, hooks, camel_case)]
struct Team {
    #[primary_key]
    id: i64,
}

/// Is always written.
#[entity("notes", response)]
struct Note {
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
