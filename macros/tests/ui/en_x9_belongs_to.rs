//! EN-X9: `#[belongs_to]` without a target, or with arguments that it does not have.

use pravel_orm::prelude::*;

/// The other table.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Refers to it in wrong ways.
#[entity("notes")]
struct Note {
    #[primary_key]
    id: i64,
    #[belongs_to]
    a_id: i64,
    #[belongs_to(on_delete = Cascade)]
    b_id: i64,
    #[belongs_to("User")]
    c_id: i64,
    #[belongs_to(User, onDelete = Cascade)]
    d_id: i64,
    #[belongs_to(User, on_delete = "CASCADE")]
    e_id: i64,
    #[belongs_to(User, on_delete = Cascade, on_delete = SetNull)]
    f_id: i64,
    #[belongs_to(User on_delete = Cascade)]
    g_id: i64,
    #[belongs_to = User]
    h_id: i64,
}

/// Does nothing.
fn main() {}
