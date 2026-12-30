//! EN-X4: arguments that `#[entity]` does not have, or in a wrong order.

use pravel_orm::prelude::*;

/// Names the argument.
#[entity(name = "a")]
struct Named {
    #[primary_key]
    id: i64,
}

/// Has the name behind `hooks`.
#[entity(hooks, "b")]
struct Order {
    #[primary_key]
    id: i64,
}

/// Has no comma.
#[entity("c" hooks)]
struct Comma {
    #[primary_key]
    id: i64,
}

/// Has the name without quotes, and an unknown word.
#[entity(users, hook)]
struct Words {
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
