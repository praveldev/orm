//! EN-X3: generic parameters and a `where` clause.

use pravel_orm::prelude::*;

/// Has a parameter.
#[entity("a")]
struct Generic<T> {
    #[primary_key]
    id: T,
}

/// Has a clause.
#[entity("b")]
struct Bound
where
    i64: Copy,
{
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
