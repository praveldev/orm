//! CL-X5 and EN-X12: a setting and an attribute twice.

use pravel_orm::prelude::*;

/// Repeats itself.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(name = "a", index, name = "b")]
    a: String,
    #[column(default = 0, default = now())]
    b: i64,
    #[column(index)]
    #[column(name = "c")]
    c: String,
}

/// Does nothing.
fn main() {}
