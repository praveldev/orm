//! A derive of `Serialize` on a row that `#[exclude]` keeps out of answers. It would write every field.

use pravel_orm::prelude::*;

/// Has the derive below.
#[entity("users")]
#[exclude]
#[derive(Eq, serde::Serialize)]
struct User {
    #[primary_key]
    id: i64,
    password: String,
}

/// Has it under a condition that holds.
#[entity("teams")]
#[cfg_attr(all(), derive(serde::Serialize))]
#[exclude]
struct Team {
    #[primary_key]
    id: i64,
    token: String,
}

/// Does nothing.
fn main() {}
