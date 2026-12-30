//! EN-X25: a target with the name of an item in the generated module.

use pravel_orm::prelude::*;

/// The model of a car.
#[entity("models")]
struct Model {
    #[primary_key]
    id: i64,
}

/// Would refer to itself.
#[entity("cars")]
struct Car {
    #[primary_key]
    id: i64,
    #[belongs_to(Model)]
    model_id: i64,
}

/// Does nothing.
fn main() {}
