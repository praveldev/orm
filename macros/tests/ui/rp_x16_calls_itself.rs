//! RP-X16 and QY-X4: a method that hides one of `Repository` and means to call it.

use pravel_orm::prelude::*;

/// One user.
#[entity("users")]
pub struct User {
    #[primary_key]
    pub id: i64,
    pub active: bool,
}

/// Names the database.
pub struct MainDb;

/// The users.
#[repository(User, MainDb)]
impl Users {
    /// Would need `(**self).find_all()`.
    pub async fn find_all() -> pravel::Result<Vec<User>> {
        self.find_all().await
    }
}

/// Is never reached.
fn main() {}
