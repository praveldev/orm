//! EN-X26: fields that give no name of a variant.

use pravel_orm::prelude::*;

/// Has a field that begins with a digit, but for `_`.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
    _2fa_id: i64,
    #[belongs_to(User, to = _1)]
    parent_id: i64,
}

/// Does nothing.
fn main() {}
