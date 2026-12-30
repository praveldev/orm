//! EN-X12: an attribute twice on a field.

use pravel_orm::prelude::*;

/// Repeats itself.
#[entity("users")]
struct User {
    #[primary_key]
    #[sea_orm(primary_key)]
    id: i64,
    #[unique]
    #[unique]
    name: String,
    #[belongs_to(User)]
    #[belongs_to(User)]
    parent_id: Option<i64>,
}

/// Does nothing.
fn main() {}
