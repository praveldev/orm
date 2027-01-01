//! CL-X1: a setting that does not exist.

use pravel_orm::prelude::*;

/// Has a typing error, which SeaORM would ignore.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(defualt = 0)]
    f0: i64,
    #[column(text)]
    f1: String,
}

/// Does nothing.
fn main() {}
