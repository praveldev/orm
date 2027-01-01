//! CL-X3: a part that is no setting.

use pravel_orm::prelude::*;

/// Has values without names, and one comma too many.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column("text")]
    f0: String,
    #[column(a::b = 1)]
    f1: String,
    #[column(index,, name = "n")]
    f2: String,
    #[column = "text"]
    g: String,
}

/// Does nothing.
fn main() {}
