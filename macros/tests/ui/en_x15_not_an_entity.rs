//! EN-X15: a relation to a type that is no entity.

use pravel_orm::prelude::*;

/// Is not a table.
struct Dto;

/// Refers to it.
#[entity("notes")]
struct Note {
    #[primary_key]
    id: i64,
    #[belongs_to(Dto)]
    dto_id: i64,
}

/// Does nothing.
fn main() {}
