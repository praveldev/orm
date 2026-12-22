//! The module that connects to a database.

use std::sync::Arc;

use pravel::{Export, Module, ModuleBuilder, ModuleOptions, OptionsModule, ProviderCell, Result};

use crate::{Database, OrmOptions};

/// Connects to the database that `O` describes, and closes it at shutdown (`TypeOrmModule.forRoot`). Exports
/// `Database<O>`. For several databases, import it with several markers; one marker imported in many places is one
/// pool.
///
/// The connection is made while the module is created, with the retries of [`OrmOptions`], so that a wrong URL
/// stops the start and not the first request. A test replaces `Database<O>` with `override_provider`, and then
/// nothing connects.
pub struct OrmModule<O: ModuleOptions<Options = OrmOptions>> {
    database: Arc<Database<O>>,
}

impl<O: ModuleOptions<Options = OrmOptions>> Module for OrmModule<O> {
    type Imports = (Arc<OptionsModule<O>>,);

    /// Connects and runs the migrations. Fails with [`OrmError`](crate::OrmError), or with the error of the
    /// migrations.
    async fn create((options,): Self::Imports) -> Result<Self> {
        let cell = ProviderCell::<Database<O>>::new();
        let database = cell
            .get_or_init(async {
                let options = options.get::<OrmOptions>();
                Ok(Arc::new(Database::<O>::connect(&options).await?))
            })
            .await?;
        Ok(Self { database })
    }

    /// Closes the pool at shutdown.
    fn configure(self: &Arc<Self>, module: &mut ModuleBuilder) {
        module.on_application_shutdown(&self.database);
    }
}

impl<O: ModuleOptions<Options = OrmOptions>> Export<Database<O>> for OrmModule<O> {
    /// Returns the database, the same one for every importer.
    fn export(&self) -> Arc<Database<O>> {
        self.database.clone()
    }
}
