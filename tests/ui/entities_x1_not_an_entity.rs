//! Only an entity can be listed.

use pravel_orm::OrmOptions;

/// Not an entity.
struct User;

/// Lists a struct that is not an entity.
fn main() {
    let _ = OrmOptions::new("sqlite::memory:").entities(|list| list.register(User));
}
