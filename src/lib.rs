//! Databases for pravel through [SeaORM](sea_orm), the counterpart of `@nestjs/typeorm`.
//!
//! | NestJS | pravel |
//! |---|---|
//! | `TypeOrmModule.forRoot(options)` | [`OrmModule<O>`] with a marker `O: ModuleOptions<Options = OrmOptions>` |
//! | `TypeOrmModule.forFeature([User])`, `@InjectRepository(User)` | [`Repository<Target, O>`] in `providers` and in `constructor` |
//! | `@Entity()`, `@PrimaryGeneratedColumn()`, `@ManyToOne` | [`macro@entity`] |
//! | `Repository.extend({ .. })`, `@EntityRepository` | [`macro@repository`] |
//! | `DataSource` | [`Database<O>`] |
//! | `dataSource.transaction(..)`, `QueryRunner` | [`Database::transaction`], [`Database::begin`] and [`Transaction`] |
//! | `find()`, `find({ where })`, `findOne({ where })` | [`Repository::find_all`], [`Repository::find`] and [`Repository::find_one`] |
//! | `find({ where, order, skip, take })`, `findAndCount` | [`Repository::find_with`] and [`Repository::find_and_count`] with [`FindOptions`] |
//! | `manager.getRepository(User)` | [`Transaction::repository`] |
//! | `@DeleteDateColumn`, `softDelete`, `restore`, `withDeleted` | [`SoftDelete`] and [`SoftDeleteRepository`] |
//! | `migrations` with `migrationsRun`, `runMigrations` | `OrmOptions::migrations`, `Database::run_migrations`, cargo feature `migrations` |
//! | `typeorm migration:run`, `migration:revert` and `migration:show` with a `DataSource` | `cli::Cli` in `examples/orm.rs`, cargo feature `migrations` |
//! | `typeorm migration:generate`, `schema:log`, `schema:sync` and `schema:drop`; `entities` | the same tool; `OrmOptions::entities` |
//! | `typeorm query` | `query` of the same tool, for SQLite only so far |
//! | `synchronize: true` | `OrmOptions::synchronize`, cargo feature `synchronize` |
//! | `dataSource.query`, `queryRunner.query` | [`Database::query`], `query_one`, `query_tuples`, `query_one_tuple` and `execute`, also on [`Transaction`] |
//! | a filter for `QueryFailedError` | [`OrmExceptionFilter`] |
//!
//! No database is on by default: choose them in the application with the cargo features `postgres`, `mysql` and
//! `sqlite`, and `tls` for encrypted connections.
//!
//! An application declares `pravel-orm` only. The types of SeaORM and sqlx are part of this API: the file of an
//! entity starts with `use pravel_orm::prelude::*;`, see [`prelude`], and the rest of SeaORM is at
//! [`pravel_orm::sea_orm`](sea_orm). The types of columns are cargo features of this crate with the names of
//! SeaORM: `with-chrono`, `with-time`, `with-uuid`, `with-json`, `with-rust_decimal` and `with-bigdecimal`; `mock`
//! brings `MockDatabase` for tests. None is on by default. `with-json` of SeaORM is always on, so that a row with such a
//! type is written as JSON. `openapi` gives each row of [`macro@entity`] a schema.
//!
//! Nothing changes the tables unless the options ask for it. Write migrations in Rust with the cargo feature
//! `migrations` and the module `migrations`, or run any other tool with [`OrmOptions::migrations_run`]. For
//! development and tests, the cargo feature `synchronize` creates what the tables of the entities lack. Both features
//! are off by default.
//!
//! # Example
//!
//! The marker `MainDb` says which database, and aliases keep it out of every other file. An application lists a
//! repository in `providers` for each table it reads, and imports the module of the database next to it.
//!
//! ```
//! use pravel::{ModuleOptions, prelude::*};
//! use pravel_orm::{OrmExceptionFilter, OrmOptions, prelude::*};
//! use account::Entity as Account;
//! use user::Entity as User;
//!
//! mod user {
//!     use pravel_orm::prelude::*;
//!     #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
//!     #[sea_orm(table_name = "users")]
//!     pub struct Model { #[sea_orm(primary_key)] pub id: i64, pub name: String }
//!     #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
//!     pub enum Relation {}
//!     impl ActiveModelBehavior for ActiveModel {}
//! }
//!
//! mod account {
//!     use pravel_orm::prelude::*;
//!     #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
//!     #[sea_orm(table_name = "accounts")]
//!     pub struct Model { #[sea_orm(primary_key)] pub id: i64, pub user_id: i64 }
//!     #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
//!     pub enum Relation {}
//!     impl ActiveModelBehavior for ActiveModel {}
//! }
//!
//! /// The main database.
//! pub struct MainDb;
//!
//! impl ModuleOptions for MainDb {
//!     type Options = OrmOptions;
//!     type Imports = ();
//!
//!     /// A real application reads the URL from its settings.
//!     async fn create((): ()) -> Result<OrmOptions> {
//!         Ok(OrmOptions::new("sqlite::memory:").migrations_run(|db| async move {
//!             db.execute_unprepared("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)").await?;
//!             db.execute_unprepared("CREATE TABLE accounts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL)")
//!                 .await?;
//!             Ok(())
//!         }))
//!     }
//! }
//!
//! pub type DatabaseModule = pravel_orm::OrmModule<MainDb>;
//! pub type Database = pravel_orm::Database<MainDb>;
//! pub type Repository<E> = pravel_orm::Repository<E, MainDb>;
//!
//! #[injectable]
//! impl UsersService {
//!     fn constructor(users: Repository<User>, accounts: Repository<Account>, db: Database);
//!
//!     pub async fn rename(id: i64, name: String) -> Result<user::Model> {
//!         let user = self.users.find_one_by_id(id).await?.ok_or_else(|| NotFoundException::new(""))?;
//!         let mut user = user.into_active_model();
//!         user.name = Set(name);
//!         self.users.update(user).await
//!     }
//!
//!     pub async fn register(name: String) -> Result<user::Model> {
//!         self.db
//!             .transaction(async |tx| {
//!                 let user = user::ActiveModel { name: Set(name), ..Default::default() };
//!                 let user = self.users.with_transaction(tx).insert(user).await?;
//!                 let account = account::ActiveModel { user_id: Set(user.id), ..Default::default() };
//!                 self.accounts.with_transaction(tx).insert(account).await?;
//!                 Ok(user)
//!             })
//!             .await
//!     }
//! }
//!
//! #[module(
//!     imports = [DatabaseModule],
//!     providers = [UsersService, Repository<User>, Repository<Account>],
//!     exports = [UsersService],
//! )]
//! pub struct UsersModule;
//!
//! #[module(imports = [UsersModule], providers = [{ provide: APP_FILTER, use_class: OrmExceptionFilter }])]
//! pub struct AppModule;
//!
//! # #[pravel::main]
//! # async fn main() -> Result<()> {
//! let app = Factory::create_application_context::<UsersModule>().await?;
//! let users = app.get::<UsersService>();
//! let ada = users.register("Ada".to_owned()).await?;
//! assert_eq!(users.rename(ada.id, "Eve".to_owned()).await?.name, "Eve");
//! # Factory::create::<AppModule>().await?;
//! # Ok(())
//! # }
//! ```

mod aggregate;
/// The commands for the database (cargo feature `migrations`).
#[cfg(feature = "migrations")]
pub mod cli;
#[cfg(doctest)]
mod compile_errors;
mod connect;
mod database;
#[cfg(feature = "migrations")]
mod diff;
#[cfg(any(feature = "migrations", feature = "synchronize"))]
mod entities;
mod error;
mod filter;
mod find_options;
/// Migrations written in Rust (cargo feature `migrations`).
#[cfg(feature = "migrations")]
pub mod migrations;
mod module;
mod options;
mod repository;
mod soft_delete;
mod sql;
#[cfg(any(feature = "migrations", feature = "synchronize"))]
mod synchronize;
mod target;
mod transaction;
mod write;

/// What the code that the macros write names. It is not part of the API.
#[doc(hidden)]
pub mod __private {
    /// The schemars of `pravel-openapi`, which `#[entity]` derives `JsonSchema` through. Naming it here loads that
    /// crate into every crate with a row, so that handlers find the schemas without a `use` of their own.
    /// By hand: depend on `schemars`, derive it, and write `use pravel_openapi as _;`.
    #[cfg(feature = "openapi")]
    pub use pravel_openapi::schemars;

    /// The type of a field of a row that is written as JSON. It exists for its message, which names `#[exclude]` where
    /// the error of serde proposes a derive.
    #[diagnostic::on_unimplemented(
        message = "`{Self}` cannot be written as JSON. When no answer may show it, write `#[exclude]` on the field; \
                   otherwise put `#[interface]` on the type",
        label = "not written as JSON"
    )]
    pub trait WrittenAsJson {}

    #[diagnostic::do_not_recommend]
    impl<T: pravel::serde::Serialize + ?Sized> WrittenAsJson for T {}

    /// Compiles only for a type that is written as JSON. `#[entity]` calls it for each field without `#[exclude]`. By
    /// hand there is nothing to write: the derive of `Serialize` checks the same.
    pub const fn written_as_json<T: WrittenAsJson + ?Sized>() {}
}

/// What the file of an entity needs, and what a service needs to change rows: `use pravel_orm::prelude::*;`. It
/// corresponds to the imports from `typeorm`, such as `import { Column, Entity } from 'typeorm'`.
///
/// It brings the name `sea_orm` into scope, because the derives of SeaORM write paths that start with `sea_orm::`.
/// [`Value`](sea_orm::Value) is in `pravel::prelude` too, as another type: a file that imports both preludes and uses
/// the name also needs `use pravel::Value;` or `use pravel_orm::sea_orm::Value;`.
///
/// ```
/// use pravel::prelude::*;
/// use pravel::Value;
/// use pravel_orm::prelude::*;
///
/// /// Takes the JSON value of `pravel`, not the one of SeaORM.
/// fn show(value: Value) -> String {
///     value.to_string()
/// }
/// # fn main() {}
/// ```
///
/// [`Database`], [`Repository`] and the rest of this crate are left out, so that an application can give its own
/// aliases those names. Traits for queries are imported by name: `use pravel_orm::sea_orm::{QueryOrder, QuerySelect};`.
///
/// By hand, without the prelude: `use pravel_orm::sea_orm::{self, entity::prelude::*};`. Without `self` the derives
/// do not compile.
pub mod prelude {
    pub use pravel_orm_macros::{entity, repository};
    pub use sea_orm;
    pub use sea_orm::entity::prelude::*;
    pub use sea_orm::{Condition, FromQueryResult, IntoActiveModel, Set};
}

pub use aggregate::Summable;
pub use database::Database;
#[cfg(any(feature = "migrations", feature = "synchronize"))]
pub use entities::Entities;
pub use error::OrmError;
pub use filter::OrmExceptionFilter;
pub use find_options::FindOptions;
pub use module::OrmModule;
pub use options::OrmOptions;
pub use pravel_orm_macros::{entity, repository};
pub use repository::{LockMode, Repository};
pub use sea_orm;
pub use soft_delete::{AllRows, LiveRows, RowScope, SoftDelete, SoftDeleteRepository};
pub use sqlx;
pub use target::EntityTarget;
pub use transaction::Transaction;

/// Compiles the Rust blocks of the README as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;

/// Compiles the Rust blocks of the agent skill as doctests.
#[cfg(doctest)]
#[doc = include_str!("../skills/pravel-orm/SKILL.md")]
pub struct SkillDoctests;
