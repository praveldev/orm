//! The commands of `pravel_orm::cli::Cli` against a server, shared by the tests of PostgreSQL and MySQL.

use std::marker::PhantomData;

use pravel::{ModuleOptions, prelude::*};
use pravel_orm::{OrmOptions, cli::Cli, migrations::MigratorTrait};
use serde_json::Value;

use crate::server;

/// The server of the environment with the migrations of `M`.
pub struct Migrated<M>(PhantomData<M>);

impl<M: MigratorTrait + Send + Sync + 'static> ModuleOptions for Migrated<M> {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns the options of the server, with `M`.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(OrmOptions::new(server::url()).migrator::<M>())
    }
}

/// Removes what these tests make.
pub const CLEAN: [&str; 4] = [
    "DROP TABLE IF EXISTS cli_first",
    "DROP TABLE IF EXISTS cli_second",
    "DROP TABLE IF EXISTS cli_half",
    "DROP TABLE IF EXISTS seaql_migrations",
];

/// Runs a command with `--json` for the migrations of `M` and returns the exit code and the answer.
pub async fn command<M: MigratorTrait + Send + Sync + 'static>(command: &str) -> (u8, Value) {
    let args = [command.to_owned(), "--json".to_owned()];
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let code = Cli::new()
        .database::<Migrated<M>>()
        .run_with(&args, &mut out, &mut errors)
        .await;
    assert_eq!(String::from_utf8_lossy(&errors), "");
    (code, serde_json::from_slice(&out).unwrap())
}
