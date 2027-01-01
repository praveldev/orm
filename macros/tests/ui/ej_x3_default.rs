//! `#[default]` on a column, which is not read from JSON.

use pravel_orm::prelude::*;

/// One product.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[default(0)]
    stock: i64,
}

/// Does nothing.
fn main() {}
