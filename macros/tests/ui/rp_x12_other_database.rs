//! RP-X12: a transaction of another database.

use pravel_orm::{Transaction, prelude::*};

/// One user.
#[entity("users")]
pub struct User {
    #[primary_key]
    pub id: i64,
    pub active: bool,
}

/// Names the database.
pub struct MainDb;

/// Names another one.
pub struct OtherDb;

/// The users.
#[repository(User, MainDb)]
impl Users {}

/// Mixes the two.
fn mix(users: &Users, tx: &Transaction<OtherDb>) {
    users.with_transaction(tx);
}

/// Is never reached.
fn main() {}
