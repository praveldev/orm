//! What `#[pravel::interface]` reports about the attributes of a column points at them through `#[entity]` too.

use pravel_orm::prelude::*;

/// One user.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
    #[expose("label")]
    name: String,
    #[cfg_attr(all(), exclude)]
    password_hash: String,
}

/// Does nothing.
fn main() {}
