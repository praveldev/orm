//! CL-X4: a value that is missing, empty or of another kind.

use pravel_orm::prelude::*;

/// Has settings with wrong values.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(name)]
    f0: String,
    #[column(name = 1)]
    f1: String,
    #[column(name = "")]
    f2: String,
    #[column(name("a"))]
    f3: String,
    #[column(type = text)]
    f4: String,
    #[column(type = "")]
    f5: String,
    #[column(index = true)]
    f6: String,
    #[column(unique)]
    f7: String,
    #[column(unique = true)]
    f8: String,
    #[column(comment = ' ')]
    f9: String,
    #[column(renamed_from =)]
    f10: String,
    #[column(default)]
    f11: String,
}

/// Does nothing.
fn main() {}
