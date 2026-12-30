//! EN-X11: two delete dates.

use pravel_orm::prelude::*;

/// Is deleted twice.
#[entity("notes")]
struct Note {
    #[primary_key]
    id: i64,
    #[delete_date]
    deleted_at: Option<ChronoDateTimeUtc>,
    #[delete_date]
    removed_at: Option<ChronoDateTimeUtc>,
}

/// Does nothing.
fn main() {}
