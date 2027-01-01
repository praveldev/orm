//! CL-X9: defaults that are neither a value nor SQL.

use pravel_orm::prelude::*;

/// Has values of the program and expressions.
#[entity("products")]
struct Product {
    #[primary_key]
    id: i64,
    #[column(default = DEFAULT_PRICE)]
    f0: i64,
    #[column(default = Role::Admin)]
    f1: String,
    #[column(default = Role::first())]
    f2: String,
    #[column(default = nextval("a"))]
    f3: i64,
    #[column(default = sql())]
    f4: i64,
    #[column(default = sql(1))]
    f5: i64,
    #[column(default = sql(""))]
    f6: i64,
    #[column(default = || 1)]
    f7: i64,
    #[column(default = 1 + 2)]
    f8: i64,
    #[column(default = 'a')]
    f9: String,
}

/// Does nothing.
fn main() {}
