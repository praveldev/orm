//! EN-X28: attributes of `#[entity]` inside `#[cfg_attr]`.

use pravel_orm::prelude::*;

/// Has a key and a setting under a condition, and is not told that it has no key.
#[entity("users")]
struct User {
    #[cfg_attr(all(), primary_key)]
    id: i64,
    #[cfg_attr(all(), column(name = "mail"))]
    email: String,
}

/// Does nothing.
fn main() {}
