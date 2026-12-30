//! EN-X30: values of `related` other than `false`.

use pravel_orm::prelude::*;

/// Says what is so anyway.
#[entity("notes")]
struct Note {
    #[primary_key]
    id: i64,
    #[belongs_to(Note, related = true)]
    a_id: i64,
    #[belongs_to(Note, related = "no")]
    b_id: i64,
    #[belongs_to(Note, related = false, related = false)]
    c_id: i64,
}

/// Does nothing.
fn main() {}
