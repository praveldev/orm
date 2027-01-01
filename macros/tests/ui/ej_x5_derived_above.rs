//! A derive of `Serialize` above `#[entity]`, which has run before.

use pravel_orm::prelude::*;

/// One user.
#[derive(serde::Serialize)]
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
