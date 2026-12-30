//! RP-X7: a query that would be derived from its name. The other methods are compiled, so only their own mistakes are reported.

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

/// Has a method without a body.
#[repository(User, MainDb)]
impl Users {
    /// Has none.
    pub async fn find_by_active(active: bool) -> pravel::Result<Vec<User>>;

    /// Has a mistake of its own.
    pub async fn all() -> pravel::Result<Vec<User>> {
        self.fnd().await
    }
}

/// Is never reached.
fn main() {}
