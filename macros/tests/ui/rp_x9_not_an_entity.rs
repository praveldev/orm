//! RP-X9: a type that is no entity.

use pravel_orm::prelude::*;

/// Names the database.
pub struct MainDb;

/// Has no table.
pub struct Plain;

/// The rows.
#[repository(Plain, MainDb)]
impl Plains {}

/// Is never reached.
fn main() {}
