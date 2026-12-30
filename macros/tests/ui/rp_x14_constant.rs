//! RP-X14: a constant of the class without the brackets of `<Users>::PAGE`.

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
    /// The size of a page.
    pub const PAGE: u64 = 20;
}

/// Reads the constant.
fn main() {
    let _ = Users::PAGE;
}
