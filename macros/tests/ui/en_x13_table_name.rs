//! EN-X13: the name of the table as in SeaORM.

use pravel_orm::prelude::*;

/// Has two names.
#[entity]
#[sea_orm(table_name = "users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Does nothing.
fn main() {}
