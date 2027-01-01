//! CL-X11: SQL in quotes, which would be stored as a text.

use pravel_orm::prelude::*;

/// Has defaults that are not what they look like.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(default = "now()")]
    f0: ChronoDateTimeUtc,
    #[column(default = "CURRENT_TIMESTAMP")]
    f1: ChronoDateTimeUtc,
    #[column(default = "1 + random()")]
    f2: String,
}

/// Does nothing.
fn main() {}
