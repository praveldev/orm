//! A type without `Serialize`: the first error of each field says `#[exclude]`, before that of serde.

use pravel_orm::prelude::*;

/// A hash that no answer may show.
#[derive(Clone, Debug, PartialEq, DeriveValueType)]
pub struct PasswordHash(pub String);

/// One user.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
    password_hash: PasswordHash,
}

/// Does nothing.
fn main() {}
