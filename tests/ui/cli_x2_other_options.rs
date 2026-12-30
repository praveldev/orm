//! A database of the tool whose options are not those of a database.

use pravel::{ModuleOptions, prelude::*};
use pravel_orm::cli::Cli;

/// The options of another module.
struct MailOptions;

impl ModuleOptions for MailOptions {
    type Options = String;
    type Imports = ();

    /// Returns an address.
    async fn create((): ()) -> Result<String> {
        Ok(String::new())
    }
}

fn main() {
    Cli::new().database::<MailOptions>();
}
