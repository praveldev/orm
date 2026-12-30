//! EN-X18: the implementation without `hooks`.

use pravel_orm::prelude::*;

/// Does not say that it has hooks.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

impl ActiveModelBehavior for user::ActiveModel {}

/// Does nothing.
fn main() {}
