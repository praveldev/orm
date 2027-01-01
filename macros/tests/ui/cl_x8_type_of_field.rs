//! CL-X8: a type that does not fit the field.

use pravel_orm::prelude::*;

/// Has fields that cannot be stored so.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(type = "text")]
    f0: i64,
    #[column(type = "decimal(16, 4)")]
    f1: Option<f64>,
    #[column(type = "jsonb")]
    f2: String,
}

/// Does nothing.
fn main() {}
