//! A database of the tool that is no `ModuleOptions`.

use pravel_orm::cli::Cli;

/// Names a database, without saying how to connect to it.
struct MainDb;

fn main() {
    Cli::new().database::<MainDb>();
}
