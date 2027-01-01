//! CL-X10: a default that does not fit the field.

use pravel_orm::prelude::*;

/// Has values of other types.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(default = 1)]
    f0: bool,
    #[column(default = 1.5)]
    f1: i64,
    #[column(default = "0")]
    f2: Option<f64>,
    #[column(default = 0)]
    f3: String,
}

/// Does nothing.
fn main() {}
