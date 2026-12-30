//! RP-X5: what is not the plain name of a class.

use pravel_orm::prelude::*;

/// One user.
#[entity("users")]
pub struct User {
    #[primary_key]
    pub id: i64,
    pub active: bool,
}

/// Names the database.
pub struct MainDb;

/// Has a path.
#[repository(User, MainDb)]
impl crate::Paths {}

/// Has a type argument.
#[repository(User, MainDb)]
impl Arguments<User> {}

/// Has a parameter and a condition.
#[repository(User, MainDb)]
impl<T> Generic
where
    T: Clone,
{
}

/// Is a word of the language.
#[repository(User, MainDb)]
impl Self {}

/// Is one too.
#[repository(User, MainDb)]
impl crate {}

/// Has no name.
#[repository(User, MainDb)]
impl &'static str {}

/// Is never reached.
fn main() {}
