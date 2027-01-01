//! CL-X6: a type that `type` does not know.

use pravel_orm::prelude::*;

/// Has types that are written in another way.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(type = "txet")]
    f0: String,
    #[column(type = "TEXT")]
    f1: String,
    #[column(type = "varchar")]
    f2: String,
    #[column(type = "decimal(16)")]
    f3: String,
}

/// Does nothing.
fn main() {}
