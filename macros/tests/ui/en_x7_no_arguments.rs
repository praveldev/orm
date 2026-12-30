//! EN-X7: arguments of attributes that take none.

use pravel_orm::prelude::*;

/// Has too many arguments.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
    #[unique(name)]
    name: String,
    #[delete_date = "now"]
    deleted_at: Option<ChronoDateTimeUtc>,
}

/// Does nothing.
fn main() {}
