//! EN-X29: two fields that give one variant of `Relation`.

use pravel_orm::prelude::*;

/// Has an author twice.
#[entity("notes")]
struct Note {
    #[primary_key]
    id: i64,
    #[belongs_to(Note)]
    author: i64,
    #[belongs_to(Note)]
    author_id: i64,
}

/// Does nothing.
fn main() {}
