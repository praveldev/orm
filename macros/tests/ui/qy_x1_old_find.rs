//! QY-X1: `find` without a condition, as in 0.2.0. Every row is `find_all`.

use pravel_orm::{Repository, prelude::*};

/// The database.
struct MainDb;

/// One user.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Asks a repository for every row by the old name.
async fn old(users: &Repository<User, MainDb>) {
    let _ = users.find().await;
}

/// Asks the row for every row by the old name.
fn main() {
    let _ = User::find();
}
