//! EN-X19: a module with the name of the generated one.

use pravel_orm::prelude::*;

/// Is there already.
mod user {}

/// Needs a module `user`.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
