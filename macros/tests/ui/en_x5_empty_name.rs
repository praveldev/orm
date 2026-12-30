//! EN-X5: names that are not those of a table.

use pravel_orm::prelude::*;

/// Has no name.
#[entity("")]
struct User {
    #[primary_key]
    id: i64,
}

/// Has the schema in its name.
#[entity("app.teams")]
struct Team {
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
