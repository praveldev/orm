//! Migrations that are no `MigratorTrait`.

use pravel_orm::OrmOptions;

/// A list that is not a `Migrator`.
struct Migrator;

fn main() {
    OrmOptions::new("sqlite:app.db").migrator::<Migrator>();
}
