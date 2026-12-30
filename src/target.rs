//! What a repository can be asked for.

use sea_orm::EntityTrait;

/// What a repository can be asked for (`EntityTarget` of TypeORM): the entity of SeaORM, or the row type that
/// [`#[entity]`](macro@crate::entity) declares. Implemented for every entity; `#[entity]` implements it for the row.
///
/// By hand, for a row type of your own: `impl EntityTarget for user::Model { type Entity = user::Entity; }`.
pub trait EntityTarget: 'static {
    /// The entity of SeaORM behind it.
    type Entity: EntityTrait;
}

impl<E: EntityTrait> EntityTarget for E {
    type Entity = E;
}
