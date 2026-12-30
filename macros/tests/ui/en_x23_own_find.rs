//! EN-X23: a function of the user with the name of a generated one.

use pravel_orm::prelude::*;

/// Has a function `find`.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

impl User {
    /// Is there already.
    fn find() {}
}

/// Does nothing.
fn main() {}
