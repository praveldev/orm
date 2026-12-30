//! EN-X6: `#[column]`, as in TypeORM.

use pravel_orm::prelude::*;

/// Marks its columns.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
    #[column]
    name: String,
    #[column(name = "mail")]
    email: String,
}

/// Does nothing.
fn main() {}
