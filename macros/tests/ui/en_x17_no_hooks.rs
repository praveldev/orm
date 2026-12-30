//! EN-X17: `hooks` without the implementation.

use pravel_orm::prelude::*;

/// Promises hooks.
#[entity("users", hooks)]
struct User {
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
