//! Mistakes that must not compile (OR-X1, X2, X4 to X6 and X13 to X17 of the spec), as doctests.
//!
//! Each block is the valid program below with one mistake, but for OR-X13 to X17, which have their own:
//!
//! ```
//! use pravel::{ModuleOptions, prelude::*};
//! use pravel_orm::{Database, OrmModule, OrmOptions, Repository};
//! use user::Entity as User;
//!
//! mod user {
//!     use sea_orm::entity::prelude::*;
//!     #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
//!     #[sea_orm(table_name = "users")]
//!     pub struct Model { #[sea_orm(primary_key)] pub id: i64 }
//!     #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
//!     pub enum Relation {}
//!     impl ActiveModelBehavior for ActiveModel {}
//! }
//!
//! pub struct MainDb;
//! impl ModuleOptions for MainDb {
//!     type Options = OrmOptions;
//!     type Imports = ();
//!     async fn create((): ()) -> Result<OrmOptions> { Ok(OrmOptions::new("sqlite::memory:")) }
//! }
//! pub struct ReportsDb;
//!
//! #[injectable]
//! impl UsersService {
//!     fn constructor(users: Repository<User, MainDb>);
//! }
//!
//! #[module(imports = [OrmModule<MainDb>], providers = [UsersService, Repository<User, MainDb>])]
//! struct UsersModule;
//!
//! async fn use_them(users: Repository<User, MainDb>, db: Database<MainDb>, user: user::Model) -> Result<()> {
//!     let tx = db.begin().await?;
//!     users.with_transaction(&tx).find().await?;
//!     users.update(sea_orm::IntoActiveModel::into_active_model(user)).await?;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
//!
//! OR-X1: a repository that is not listed in `providers`.
//!
//! ```compile_fail,E0277
//! use pravel::{ModuleOptions, prelude::*};
//! use pravel_orm::{OrmModule, OrmOptions, Repository};
//! use user::Entity as User;
//!
//! mod user {
//!     use sea_orm::entity::prelude::*;
//!     #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
//!     #[sea_orm(table_name = "users")]
//!     pub struct Model { #[sea_orm(primary_key)] pub id: i64 }
//!     #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
//!     pub enum Relation {}
//!     impl ActiveModelBehavior for ActiveModel {}
//! }
//!
//! pub struct MainDb;
//! impl ModuleOptions for MainDb {
//!     type Options = OrmOptions;
//!     type Imports = ();
//!     async fn create((): ()) -> Result<OrmOptions> { Ok(OrmOptions::new("sqlite::memory:")) }
//! }
//!
//! #[injectable]
//! impl UsersService {
//!     fn constructor(users: Repository<User, MainDb>);
//! }
//!
//! #[module(imports = [OrmModule<MainDb>], providers = [UsersService])]
//! struct UsersModule;
//! # fn main() {}
//! ```
//!
//! OR-X2: a repository in a module that does not import the database.
//!
//! ```compile_fail,E0277
//! use pravel::{ModuleOptions, prelude::*};
//! use pravel_orm::{OrmOptions, Repository};
//! use user::Entity as User;
//!
//! mod user {
//!     use sea_orm::entity::prelude::*;
//!     #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
//!     #[sea_orm(table_name = "users")]
//!     pub struct Model { #[sea_orm(primary_key)] pub id: i64 }
//!     #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
//!     pub enum Relation {}
//!     impl ActiveModelBehavior for ActiveModel {}
//! }
//!
//! pub struct MainDb;
//! impl ModuleOptions for MainDb {
//!     type Options = OrmOptions;
//!     type Imports = ();
//!     async fn create((): ()) -> Result<OrmOptions> { Ok(OrmOptions::new("sqlite::memory:")) }
//! }
//!
//! #[module(providers = [Repository<User, MainDb>])]
//! struct UsersModule;
//! # fn main() {}
//! ```
//!
//! OR-X4: a transaction of another database.
//!
//! ```compile_fail,E0308
//! use pravel::prelude::*;
//! use pravel_orm::{Database, Repository};
//! use user::Entity as User;
//!
//! mod user {
//!     use sea_orm::entity::prelude::*;
//!     #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
//!     #[sea_orm(table_name = "users")]
//!     pub struct Model { #[sea_orm(primary_key)] pub id: i64 }
//!     #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
//!     pub enum Relation {}
//!     impl ActiveModelBehavior for ActiveModel {}
//! }
//!
//! pub struct MainDb;
//! pub struct ReportsDb;
//!
//! async fn use_them(users: Repository<User, MainDb>, reports: Database<ReportsDb>) -> Result<()> {
//!     let tx = reports.begin().await?;
//!     users.with_transaction(&tx).find().await?;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
//!
//! OR-X5: `update` with a model, which SeaORM would answer with success without writing anything.
//!
//! ```compile_fail,E0308
//! use pravel::prelude::*;
//! use pravel_orm::Repository;
//! use user::Entity as User;
//!
//! mod user {
//!     use sea_orm::entity::prelude::*;
//!     #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
//!     #[sea_orm(table_name = "users")]
//!     pub struct Model { #[sea_orm(primary_key)] pub id: i64 }
//!     #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
//!     pub enum Relation {}
//!     impl ActiveModelBehavior for ActiveModel {}
//! }
//!
//! pub struct MainDb;
//!
//! async fn use_them(users: Repository<User, MainDb>, user: user::Model) -> Result<()> {
//!     users.update(user).await?;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
//!
//! OR-X6: the model in place of the entity.
//!
//! ```compile_fail,E0277
//! use pravel::{ModuleOptions, prelude::*};
//! use pravel_orm::{OrmModule, OrmOptions, Repository};
//!
//! mod user {
//!     use sea_orm::entity::prelude::*;
//!     #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
//!     #[sea_orm(table_name = "users")]
//!     pub struct Model { #[sea_orm(primary_key)] pub id: i64 }
//!     #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
//!     pub enum Relation {}
//!     impl ActiveModelBehavior for ActiveModel {}
//! }
//!
//! pub struct MainDb;
//! impl ModuleOptions for MainDb {
//!     type Options = OrmOptions;
//!     type Imports = ();
//!     async fn create((): ()) -> Result<OrmOptions> { Ok(OrmOptions::new("sqlite::memory:")) }
//! }
//!
//! #[module(imports = [OrmModule<MainDb>], providers = [Repository<user::Model, MainDb>])]
//! struct UsersModule;
//! # fn main() {}
//! ```
//!
//! OR-X13: `Value` in a file with both preludes. The name is in each of them, so the file says which one it means:
//!
//! ```
//! use pravel::prelude::*;
//! use pravel::Value;
//! use pravel_orm::prelude::*;
//!
//! /// Takes a value.
//! fn take(_: Value) {}
//! # fn main() {}
//! ```
//!
//! Without the import by name:
//!
//! ```compile_fail,E0659
//! use pravel::prelude::*;
//! use pravel_orm::prelude::*;
//!
//! /// Takes a value.
//! fn take(_: Value) {}
//! # fn main() {}
//! ```
//!
//! Plain SQL, as it compiles:
//!
//! ```
//! use pravel::prelude::*;
//! use pravel_orm::{Database, prelude::*};
//!
//! /// A row by name.
//! #[derive(FromQueryResult)]
//! pub struct Name {
//!     name: String,
//! }
//!
//! pub struct MainDb;
//!
//! async fn use_them(db: Database<MainDb>) -> Result<()> {
//!     let _: Vec<Name> = db.query("SELECT name FROM users WHERE id = ?", [1.into()]).await?;
//!     let _: Vec<(i64, String)> = db.query_tuples("SELECT id, name FROM users", []).await?;
//!     db.execute("UPDATE users SET name = ?", ["Ada".into()]).await?;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
//!
//! OR-X14: text made at run time without `AssertSqlSafe`.
//!
//! ```compile_fail,E0277
//! use pravel::prelude::*;
//! use pravel_orm::{Database, prelude::*};
//!
//! /// A row by name.
//! #[derive(FromQueryResult)]
//! pub struct Name {
//!     name: String,
//! }
//!
//! pub struct MainDb;
//!
//! async fn use_them(db: Database<MainDb>) -> Result<()> {
//!     db.execute(format!("DELETE FROM users"), []).await?;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
//!
//! OR-X15: a tuple in `query`, which reads by name.
//!
//! ```compile_fail,E0277
//! use pravel::prelude::*;
//! use pravel_orm::{Database, prelude::*};
//!
//! /// A row by name.
//! #[derive(FromQueryResult)]
//! pub struct Name {
//!     name: String,
//! }
//!
//! pub struct MainDb;
//!
//! async fn use_them(db: Database<MainDb>) -> Result<()> {
//!     db.query::<(i64, String)>("SELECT id, name FROM users", []).await?;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
//!
//! OR-X16: a struct in `query_tuples`, which reads by position.
//!
//! ```compile_fail,E0277
//! use pravel::prelude::*;
//! use pravel_orm::{Database, prelude::*};
//!
//! /// A row by name.
//! #[derive(FromQueryResult)]
//! pub struct Name {
//!     name: String,
//! }
//!
//! pub struct MainDb;
//!
//! async fn use_them(db: Database<MainDb>) -> Result<()> {
//!     db.query_tuples::<Name>("SELECT name FROM users", []).await?;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
//!
//! OR-X17: a parameter without `.into()`.
//!
//! ```compile_fail,E0271
//! use pravel::prelude::*;
//! use pravel_orm::{Database, prelude::*};
//!
//! /// A row by name.
//! #[derive(FromQueryResult)]
//! pub struct Name {
//!     name: String,
//! }
//!
//! pub struct MainDb;
//!
//! async fn use_them(db: Database<MainDb>) -> Result<()> {
//!     db.execute("UPDATE users SET name = ?", ["Ada"]).await?;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
