//! RP-X8: attributes of other classes below it, and a misspelt one, which is still reported.

use pravel::prelude::*;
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

/// Is injectable already.
#[repository(User, MainDb)]
#[injectable]
impl Users {}

/// Is no controller.
#[repository(User, MainDb)]
#[controller("notes")]
impl Notes {}

/// Has attributes that do not exist.
#[repository(User, MainDb)]
#[misspelt]
impl Tags {
    /// Has one too.
    #[misspelt_too]
    pub async fn all() -> Result<Vec<User>> {
        self.find_all().await
    }
}

/// Is never reached.
fn main() {}
