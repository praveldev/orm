//! QY-X2: arguments of `find` that are no condition.

use pravel_orm::{Repository, prelude::*};

/// The database.
struct MainDb;

/// One user.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Passes the same to a repository.
async fn wrong(users: &Repository<User, MainDb>) {
    let _ = users.find(1).await;
    let _ = users.find(user::Id).await;
}

/// Passes a key, and a column without a comparison.
fn main() {
    let _ = User::find(1);
    let _ = User::find(user::Id);
}
