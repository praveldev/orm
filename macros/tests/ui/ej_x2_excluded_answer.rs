//! A row with `#[exclude]` on the struct is no answer.

use pravel::prelude::*;
use pravel_orm::prelude::*;

/// One user.
#[entity("users")]
#[exclude]
pub struct User {
    #[primary_key]
    pub id: i64,
}

/// Answers with it.
#[controller("users")]
impl UsersController {
    /// Returns one.
    #[get]
    pub async fn first() -> User {
        User { id: 1 }
    }
}

/// Does nothing.
fn main() {}
