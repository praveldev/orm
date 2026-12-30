//! EN-X28: attributes of `#[entity]` inside `#[cfg_attr]`.

use pravel_orm::prelude::*;

/// Has a key under a condition, and is not told that it has none.
#[entity("users")]
struct User {
    #[cfg_attr(all(), primary_key)]
    id: i64,
}

/// Does nothing.
fn main() {}
