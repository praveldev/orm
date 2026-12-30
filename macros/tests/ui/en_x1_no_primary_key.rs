//! EN-X1: a table without a primary key. The type exists all the same, so there is one error.

use pravel_orm::prelude::*;

/// Has no key.
#[entity("users")]
struct User {
    name: String,
}

/// Uses the type.
fn show(user: &User) -> &str {
    &user.name
}

/// Calls the function.
fn main() {
    let user = User { name: "Ada".to_owned() };
    show(&user);
}
