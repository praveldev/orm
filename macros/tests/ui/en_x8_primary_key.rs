//! EN-X8: arguments that `#[primary_key]` does not have.

use pravel_orm::prelude::*;

/// Has wrong settings of its keys.
#[entity("users")]
struct User {
    #[primary_key(auto_increment = true)]
    a: i64,
    #[primary_key(uuid)]
    b: i64,
    #[primary_key = "c"]
    c: i64,
}

/// Does nothing.
fn main() {}
