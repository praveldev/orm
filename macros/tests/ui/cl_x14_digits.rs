//! CL6: a default that would lose digits on its way to an exact column.

use pravel_orm::prelude::*;

/// Decimals of the program, whose names are enough here.
type Decimal = f64;

/// Has more digits than a float keeps.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(default = 12345678901234567890.123456789)]
    price: Decimal,
}

/// Does nothing.
fn main() {}
