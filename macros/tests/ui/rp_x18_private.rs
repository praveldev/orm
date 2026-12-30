//! RP-X18: a row and a marker that are less visible than the class.

/// The rows of this module.
pub mod rows {
    use pravel_orm::prelude::*;

    /// One user.
    #[entity("users")]
    struct User {
        #[primary_key]
        id: i64,
    }

    /// Names the database.
    struct MainDb;

    /// The users.
    #[repository(User, MainDb)]
    impl Users {}
}

/// Is never reached.
fn main() {}
