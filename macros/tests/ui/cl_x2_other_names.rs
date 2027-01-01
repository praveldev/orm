//! CL-X2: the names that TypeORM and SeaORM have for settings.

use pravel_orm::prelude::*;

/// Has each of them.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(nullable)]
    f0: i64,
    #[column(select = false)]
    f1: i64,
    #[column(length = 40)]
    f2: i64,
    #[column(precision = 16)]
    f3: i64,
    #[column(scale = 4)]
    f4: i64,
    #[column(enum = Status)]
    f5: i64,
    #[column(primary)]
    f6: i64,
    #[column(primary_key)]
    f7: i64,
    #[column(insert = false)]
    f8: i64,
    #[column(update = false)]
    f9: i64,
    #[column(column_name = "a")]
    f10: i64,
    #[column(column_type = "Text")]
    f11: i64,
    #[column(default_value = 0)]
    f12: i64,
    #[column(indexed)]
    f13: i64,
    #[column(unique_key = "a")]
    f14: i64,
    #[column(default_expr = "a")]
    f15: i64,
    #[column(default_sql = "a")]
    f16: i64,
}

/// Does nothing.
fn main() {}
