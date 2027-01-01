//! CL-X13: the same setting in both attributes, and an index on a unique column.

use pravel_orm::prelude::*;

/// Says everything twice.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(name = "a", type = "text", default = "a")]
    #[sea_orm(column_name = "b", column_type = "Text", default_value = "b", default_expr = "b")]
    a: String,
    #[sea_orm(comment = "b", indexed, unique_key = "b", renamed_from = "b")]
    #[column(comment = "a", index, unique = "a", renamed_from = "a")]
    b: String,
    #[unique]
    #[column(index)]
    c: String,
}

/// Does nothing.
fn main() {}
