//! EN-X24: a repository of a type that is no entity, and a row in place of an active model.

use pravel_orm::{Repository, prelude::*};

/// The database.
struct MainDb;

/// Is not a table.
struct Dto;

/// A table.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
}

/// Asks for wrong types.
async fn wrong(dtos: &Repository<Dto, MainDb>, users: &Repository<User, MainDb>) {
    let _ = dtos.find_all().await;
    let _ = users.insert(Dto).await;
}

/// Does nothing.
fn main() {}
