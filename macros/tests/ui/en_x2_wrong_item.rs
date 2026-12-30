//! EN-X2: items that are not a struct with named fields.

use pravel_orm::prelude::*;

/// Has fields without names.
#[entity("a")]
struct Tuple(i64);

/// Has no fields.
#[entity("b")]
struct Unit;

/// Is an enum.
#[entity("c")]
enum Choice {
    /// The only one.
    One,
}

/// Is a function.
#[entity("d")]
fn function() {}

#[entity("e")]
impl Unit {}

/// Does nothing.
fn main() {}
