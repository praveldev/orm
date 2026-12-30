//! EN-X27: `SetNull` for a column that cannot be `NULL`.

use pravel_orm::prelude::*;

/// Must have a parent.
#[entity("categories")]
struct Category {
    #[primary_key]
    id: i64,
    #[belongs_to(Category, on_delete = SetNull)]
    parent_id: i64,
}

/// Does nothing.
fn main() {}
