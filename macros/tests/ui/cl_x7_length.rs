//! CL-X7: numbers that no database takes.

use pravel_orm::prelude::*;

/// A price.
#[derive(Clone, Debug, PartialEq, DeriveValueType)]
struct Price(f64);

/// Has a length, a precision and a scale that are wrong.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(type = "varchar(0)")]
    f0: String,
    #[column(type = "decimal(0, 0)")]
    f1: Price,
    #[column(type = "decimal(4, 16)")]
    f2: Price,
}

/// Does nothing.
fn main() {}
