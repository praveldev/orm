//! EN-X23 and QY-X3: functions of the user with the names of generated ones.

use pravel_orm::prelude::*;

/// Has functions `find` and `find_all`.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

impl User {
    /// Is there already.
    fn find() {}

    /// Is there too.
    fn find_all() {}
}

/// Does nothing.
fn main() {}
