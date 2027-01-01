//! EN-X16: soft delete for a table without a delete date.

use pravel_orm::{Database, SoftDeleteRepository, prelude::*};

/// The database.
struct MainDb;

/// Has no delete date.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Cannot hide deleted rows.
async fn find(users: &SoftDeleteRepository<User, MainDb>, db: &Database<MainDb>) {
    let _ = users.find_all().await;
    let _ = db.soft_delete_repository::<User>();
}

/// Does nothing.
fn main() {}
