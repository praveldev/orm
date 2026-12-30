//! The entities of one database, the counterpart of `entities` of a `DataSource`.

#[cfg(feature = "migrations")]
use sea_orm::sea_query::{
    IndexCreateStatement, TableCreateStatement, extension::postgres::TypeCreateStatement,
};
use sea_orm::{DbBackend, EntityTrait, Schema, SchemaBuilder};

/// The entities of one database, as [`OrmOptions::entities`](crate::OrmOptions::entities) and `synchronize` list them
/// (`entities` of a `DataSource`).
pub struct Entities {
    /// What `synchronize` sends from.
    builder: SchemaBuilder,
    /// The schema and name of each table that is listed.
    names: Vec<(Option<String>, String)>,
    /// The statements of each entity, to compare with the tables.
    #[cfg(feature = "migrations")]
    listed: Vec<Listed>,
    #[cfg(feature = "migrations")]
    backend: DbBackend,
}

/// The statements that make the table of one entity.
#[cfg(feature = "migrations")]
pub(crate) struct Listed {
    /// The `schema_name` of the entity.
    pub schema: Option<String>,
    pub table: TableCreateStatement,
    /// The enum types of PostgreSQL that the table needs.
    pub enums: Vec<TypeCreateStatement>,
    pub indexes: Vec<IndexCreateStatement>,
}

impl Entities {
    /// Returns a list without an entity, for a database of the kind `backend`.
    pub(crate) fn new(backend: DbBackend) -> Self {
        Self {
            builder: Schema::new(backend).builder(),
            names: Vec::new(),
            #[cfg(feature = "migrations")]
            listed: Vec::new(),
            #[cfg(feature = "migrations")]
            backend,
        }
    }

    /// Adds an entity, by the name that `#[entity]` gives it: `register(User)`. An entity that is there already is not
    /// added again. It is one entry of `entities` of a `DataSource`.
    pub fn register<E: EntityTrait>(mut self, entity: E) -> Self {
        let name = (
            entity.schema_name().map(str::to_owned),
            entity.table_name().to_owned(),
        );
        if self.names.contains(&name) {
            return self;
        }
        self.names.push(name);
        #[cfg(feature = "migrations")]
        {
            let schema = Schema::new(self.backend);
            self.listed.push(Listed {
                schema: entity.schema_name().map(str::to_owned),
                table: schema.create_table_from_entity(entity),
                enums: schema.create_enum_from_entity(entity),
                indexes: schema.create_index_from_entity(entity),
            });
        }
        self.builder = self.builder.register(entity);
        self
    }

    /// Returns what `synchronize` of SeaORM sends from.
    pub(crate) fn into_builder(self) -> SchemaBuilder {
        self.builder
    }

    /// Returns the entities in the order in which they were added.
    #[cfg(feature = "migrations")]
    pub(crate) fn listed(&self) -> &[Listed] {
        &self.listed
    }
}
