//! EN-X10: delete dates that cannot be `NULL`, or are not times.

use pravel_orm::prelude::*;

/// Is always deleted.
#[entity("notes")]
struct Note {
    #[primary_key]
    id: i64,
    #[delete_date]
    deleted_at: ChronoDateTimeUtc,
}

/// Has a flag.
#[entity("tags")]
struct Tag {
    #[primary_key]
    id: i64,
    #[delete_date]
    deleted: Option<bool>,
}

/// Does nothing.
fn main() {}
