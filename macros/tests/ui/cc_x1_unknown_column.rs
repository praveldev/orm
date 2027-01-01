//! 15.3 of the spec: a column that does not exist.

use pravel_orm::prelude::*;

/// One user.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
    name: String,
}

/// Has a typing error.
fn main() {
    let _ = User::find(user::Nmae.eq("Ada"));
}
