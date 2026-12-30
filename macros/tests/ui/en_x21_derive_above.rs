//! EN-X21: a derive that every row has, above `#[entity]`.

use pravel_orm::prelude::*;

/// Derives in the wrong order.
#[derive(Clone)]
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
