//! Databases for pravel through [SeaORM](sea_orm), the counterpart of `@nestjs/typeorm`.
//!
//! | NestJS | pravel |
//! |---|---|
//! | `TypeOrmModule.forRoot(options)` | [`OrmModule<O>`] with a marker `O: ModuleOptions<Options = OrmOptions>` |
//! | `TypeOrmModule.forFeature([User])`, `@InjectRepository(User)` | [`Repository<E, O>`] in `providers` and in `constructor` |
//! | `DataSource` | [`Database<O>`] |
//! | `dataSource.transaction(..)`, `QueryRunner` | [`Database::transaction`], [`Database::begin`] and [`Transaction`] |
//! | a filter for `QueryFailedError` | [`OrmExceptionFilter`] |
//!
//! No database is on by default: choose them in the application with the cargo features `postgres`, `mysql` and
//! `sqlite`, and `tls` for encrypted connections. The types of SeaORM and sqlx are part of this API, so the
//! application adds `sea-orm` too, with the features it needs for its types.
//!
//! Nothing here changes the tables: there is no `synchronize`. Run migrations from the deployment, or with
//! [`OrmOptions::migrations_run`].
//!
//! # Example
//!
//! The marker `MainDb` says which database, and aliases keep it out of every other file. An application lists a
//! repository in `providers` for each table it reads, and imports the module of the database next to it.
//!
//! ```
//! use pravel::{ModuleOptions, prelude::*};
//! use pravel_orm::{OrmExceptionFilter, OrmOptions};
//! use sea_orm::{ConnectionTrait, IntoActiveModel, Set};
//! use account::Entity as Account;
//! use user::Entity as User;
//!
//! mod user {
//!     use sea_orm::entity::prelude::*;
//!     #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
//!     #[sea_orm(table_name = "users")]
//!     pub struct Model { #[sea_orm(primary_key)] pub id: i64, pub name: String }
//!     #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
//!     pub enum Relation {}
//!     impl ActiveModelBehavior for ActiveModel {}
//! }
//!
//! mod account {
//!     use sea_orm::entity::prelude::*;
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
//! # #[tokio::main]
//! # async fn main() -> Result<()> {
//! let app = Factory::create_application_context::<UsersModule>().await?;
//! let users = app.get::<UsersService>();
//! let ada = users.register("Ada".to_owned()).await?;
//! assert_eq!(users.rename(ada.id, "Eve".to_owned()).await?.name, "Eve");
//! # Factory::create::<AppModule>().await?;
//! # Ok(())
//! # }
//! ```

#[cfg(doctest)]
mod compile_errors;
mod connect;
mod database;
mod error;
mod filter;
mod module;
mod options;
mod repository;
mod transaction;

pub use database::Database;
pub use error::OrmError;
pub use filter::OrmExceptionFilter;
pub use module::OrmModule;
pub use options::OrmOptions;
pub use repository::Repository;
pub use sea_orm;
pub use sqlx;
pub use transaction::Transaction;

/// Compiles the Rust blocks of the README as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;

/// Compiles the Rust blocks of the agent skill as doctests.
#[cfg(doctest)]
#[doc = include_str!("../skills/pravel-orm/SKILL.md")]
pub struct SkillDoctests;
