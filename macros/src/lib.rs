//! The attributes of `pravel-orm`: `#[entity]` declares a table and the type of its rows, as a syntax shell over the
//! derives of SeaORM, and `#[repository]` a repository with methods of your own.
//!
//! Use them through `pravel-orm`, which re-exports them. The generated code refers to `::pravel_orm` and, for
//! `#[repository]`, to `::pravel`.

mod column;
#[cfg(test)]
mod column_tests;
mod constants;
mod errors;
mod expand;
mod json;
#[cfg(test)]
mod json_tests;
mod names;
mod parse;
mod receiver;
mod repository;
#[cfg(test)]
mod repository_tests;
#[cfg(test)]
mod tests;

use proc_macro::TokenStream;

/// Declares a table and the type of its rows (`@Entity()`).
///
/// ```
/// use pravel_orm::prelude::*;
///
/// /// One user.
/// #[entity("users")]
/// pub struct User {
///     #[primary_key]
///     pub id: i64,
///     #[unique]
///     pub name: String,
/// }
///
/// /// A note of a user.
/// #[entity("notes")]
/// pub struct Note {
///     #[primary_key]
///     pub id: i64,
///     #[belongs_to(User, on_delete = Cascade)]
///     pub user_id: i64,
///     #[delete_date]
///     pub deleted_at: Option<ChronoDateTimeUtc>,
/// }
///
/// fn main() {
///     let ada = User { id: 1, name: "Ada".to_owned() };
///     let new = user::ActiveModel { name: Set("Eve".to_owned()), ..Default::default() };
///     let by_name = User::find(user::Name.eq("Ada"));
///     let everybody = User::find_all();
///     let notes = ada.find_related(Note);
/// }
/// ```
///
/// `User` is the row. It is what a repository is asked for, `Repository<User, MainDb>`, and as a value it is the
/// entity of SeaORM: `schema.register(User)`. The module `user` beside it has `ActiveModel`, `Entity`,
/// `PrimaryKey`, `Relation`, and `Column` with a constant for each column: `user::Name` is `user::Column::Name`.
/// Another file imports both: `use crate::user_entity::{User, user};`.
///
/// `User::find(condition)`, `User::find_all()` and `User::find_by_id(1)` start a query of SeaORM, which ends with
/// `.all(db.connection())` or `.one(..)`. The condition is an expression, or `Condition::all()` and `Condition::any()`
/// with `.add(..)`: an empty `Condition::all()` matches every row, and an empty `Condition::any()` none. For an entity
/// by hand, `user::Entity::find()` takes no argument.
///
/// **`find`, `find_all`, `find_by_id`, `find_related`, joins and `Repository<Note, _>` return deleted rows too**,
/// unlike `find` of TypeORM: a `#[delete_date]` alone hides nothing. `Note::find_not_deleted()` and
/// `SoftDeleteRepository<Note, _>` leave them out. `delete_by_id`, `.delete(db)` of SeaORM and `on_delete = Cascade`
/// remove rows for good.
///
/// `Repository<User, _>` and `Repository<user::Entity, _>` are two providers: write the row everywhere.
///
/// # On the struct
///
/// | Written | Meaning |
/// |---|---|
/// | `#[entity("users")]` | the name of the table |
/// | `#[entity]` | the table has the name of the struct in snake case: `OrderItem` is `order_item` |
/// | `#[entity("users", hooks)]`, `#[entity(hooks)]` | you write `impl ActiveModelBehavior`, see below |
/// | `#[entity("users", camel_case)]` | the names in the JSON are `firstName`; the columns keep theirs |
/// | `#[exclude]` below it | the row cannot be returned by a handler, see "The row as JSON" |
/// | `#[sea_orm(schema_name = "app")]` below it | the schema. A dot in the name of the table is an error |
///
/// `hooks` and `camel_case` stand in any order. The struct is at the level of a module, not inside a function. `Clone`,
/// `Debug` and `PartialEq` are derived. Write other derives **below** `#[entity]`. Functions of your own cannot be
/// called `find`, `find_all`, `find_by_id` or, with a `#[delete_date]`, `find_not_deleted`.
///
/// # On a field
///
/// A field without an attribute is a column, and `Option<..>` makes it nullable.
///
/// | Written | TypeORM |
/// |---|---|
/// | `#[primary_key]` | `@PrimaryGeneratedColumn()`; on several fields, a composite key |
/// | `#[primary_key(auto_increment = false)]` | `@PrimaryColumn()` |
/// | `#[unique]` | `unique: true` |
/// | `#[delete_date]` | `@DeleteDateColumn()`, for `SoftDeleteRepository` |
/// | `#[belongs_to(User, to = id, on_delete = Cascade, on_update = Cascade)]` | `@ManyToOne`, `@OneToMany` |
/// | `#[belongs_to(User, related = false)]` | the relation without `find_related` |
/// | `#[column(name = "..", type = "text", default = 0)]` | `@Column({ .. })`, see below |
/// | `#[exclude]`, `#[expose(name = "..")]`, `#[flatten]` | those of class-transformer, see "The row as JSON" |
/// | `#[sea_orm(..)]` | any setting of SeaORM that `#[column]` does not have, such as `extra` |
///
/// The database generates integer keys only: set the value of a key of type `String` or `Uuid`. `ChronoDateTimeUtc`
/// needs the cargo feature `with-chrono` of `pravel-orm`. `SetNull` needs a field of type `Option<..>`.
///
/// # The row as JSON
///
/// A handler can return the row. **Put `#[exclude]` on every field that no answer may show.**
///
/// ```
/// use pravel_orm::prelude::*;
///
/// #[entity("users", camel_case)]
/// pub struct User {
///     #[primary_key]
///     pub id: i64,
///     pub first_name: String,
///     #[exclude]
///     pub password_hash: String,
/// }
///
/// fn main() {
///     let user = User { id: 1, first_name: "Ada".into(), password_hash: "..".into() };
///     assert_eq!(pravel::json!(user), pravel::json!({ "id": 1, "firstName": "Ada" }));
/// }
/// ```
///
/// Nothing warns about a secret in a `String`. Give it a type of its own that does not implement `Serialize`, such as
/// `struct PasswordHash(String)` with `DeriveValueType`: then a forgotten `#[exclude]` does not compile.
///
/// `#[exclude]` on the struct means that no field is written, and a handler cannot return the row. A
/// `#[derive(Serialize)]` below `#[entity]` is then an error. Answer with a DTO, or write `impl Serialize` by hand.
///
/// `#[exclude]` does not cover what does not ask it:
///
/// - `{:?}` of the row, which prints every field unless its type hides itself;
/// - `into_json()` of SeaORM, which reads the columns;
/// - a DTO or a `json!` that copies the field;
/// - `#[serde(into = "..")]` on the struct, when the other type copies the field;
/// - on the struct, a `#[derive(Serialize)]` **above** `#[entity]`, which has run before and is not seen.
///
/// By hand, it is `#[derive(Serialize)]` on `Model`, with `#[serde(skip_serializing)]` on the field. `#[entity]` leaves
/// this to `#[pravel::interface(response)]`, so the application needs `pravel` in its manifest. What a `#[derive(..)]`
/// below names already is not derived again, and with a `#[dto(..)]` or an `#[interface(..)]` on the same struct, that
/// macro decides. `#[dto(request, response)]` is the way to a row that is also read from a body.
///
/// With the feature `openapi` of `pravel-orm`, the row also has a schema under the name of the struct, and the type of
/// each field that is written needs one.
///
/// # Settings of a column
///
/// ```
/// use pravel_orm::prelude::*;
///
/// #[entity("products")]
/// pub struct Product {
///     #[primary_key]
///     pub id: i64,
///     #[column(name = "full_name", type = "varchar(40)")]
///     pub name: String,
///     #[column(type = "char(3)", default = "EUR")]
///     pub currency: String,
///     #[column(type = "text", default = sql("''"))]
///     pub notes: String,
///     #[column(default = 0, index)]
///     pub stock: i64,
///     #[column(default = CURRENT_TIMESTAMP)]
///     pub created_at: ChronoDateTimeUtc,
/// }
/// # fn main() {}
/// ```
///
/// | Written in `#[column(..)]` | TypeORM | In `#[sea_orm(..)]` |
/// |---|---|---|
/// | `name = "full_name"` | `name` | `column_name` |
/// | `type = "text"`, `"char(3)"`, `"varchar(40)"`, `"decimal(16, 4)"`, `"jsonb"` | `type` | `column_type` |
/// | `default = 0`, `"draft"`, `true`, `-1.5` | `default: 0` | `default_value` |
/// | `default = now()`, `CURRENT_TIMESTAMP`, `sql("now() + interval '1 day'")` | `default: () => 'now()'` | `default_expr` |
/// | `comment = ".."` | `comment` | `comment`. It reaches the database on MySQL only |
/// | `index` | `@Index()` | `indexed` |
/// | `unique = "place"` | `@Unique(['shelf', 'position'])` | `unique_key`: the fields of one name are unique together |
/// | `renamed_from = "old"` | none | `renamed_from`, for `synchronize` |
///
/// The type of the field gives the type of the column, so `type` is only for `String`, `Decimal`, `Json` and types of
/// your own. **A `default` in quotes is a text, and one without quotes is SQL**: a call without arguments,
/// `CURRENT_TIMESTAMP`, `CURRENT_DATE`, `CURRENT_TIME`, or `sql("..")` for the rest. Nothing checks that the database
/// has the function.
///
/// - **MySQL takes no value as the default of `text` and `jsonb`** (error 1101), but it takes SQL, as the other
///   databases do: `default = sql("''")` and `default = sql("'{}'")`.
/// - A number with a point is passed on as a float. For `Decimal` and `BigDecimal`, one with more than 15 digits is an
///   error, and `default = sql("12345678901234567890.12")` is exact.
///
/// # Columns in queries
///
/// `user::Name` is the constant for `user::Column::Name`. The long form is for a `match`, for an entity by hand, and
/// for columns called `entity`, `model`, `some`, `none` or `ok`, which have no constant. SeaORM itself does not compile
/// with a column called `err`: give the field another name, and keep the one of the database with
/// `#[column(name = "err")]`. In the module, a constant hides a value of the file with the same name, which matters
/// only in `#[sea_orm(default_expr = "..")]`: write `super::UserId(1)` there.
///
/// # Relations
///
/// `#[belongs_to]` is on the column with the key, and is enough for both directions: `note.find_related(User)` and
/// `ada.find_related(Note)`. The relation has the name of the field without `_id`: `note::Relation::User`.
///
/// Two fields to one table, or a field that refers to its own table, have no `find_related`, because it would be
/// ambiguous. Join with `category::Relation::Parent.def()`. With `related = false` on all fields to a table but one,
/// `find_related` uses that one.
///
/// Two tables that refer to each other would both write `Related` for the pair, which is E0119. Write `related = false`
/// on one of them:
///
/// ```
/// use pravel_orm::prelude::*;
///
/// #[entity("users")]
/// pub struct User {
///     #[primary_key]
///     pub id: i64,
///     #[belongs_to(Team)]
///     pub team_id: Option<i64>,
/// }
///
/// #[entity("teams")]
/// pub struct Team {
///     #[primary_key]
///     pub id: i64,
///     #[belongs_to(User, related = false)]
///     pub leader_id: Option<i64>,
/// }
///
/// fn main() {
///     let team = Team { id: 1, leader_id: Some(2) };
///     let members = team.find_related(User);
///     let leader = team.leader_id.map(User::find_by_id);
///     let join = team::Relation::Leader.def();
/// }
/// ```
///
/// `synchronize` creates such a pair on SQLite only. On PostgreSQL and MySQL the first table would refer to one that
/// does not exist yet, and the start fails: write a migration.
///
/// A target in another crate is written as its entity, `#[belongs_to(user::Entity)]`.
///
/// # Hooks
///
/// ```
/// use pravel_orm::prelude::*;
///
/// #[entity(hooks)]
/// pub struct User {
///     #[primary_key]
///     pub id: i64,
///     pub name: String,
/// }
///
/// #[async_trait::async_trait]
/// impl ActiveModelBehavior for user::ActiveModel {
///     async fn before_save<C: ConnectionTrait>(mut self, _: &C, _insert: bool) -> Result<Self, DbErr> {
///         if let Set(name) = &self.name {
///             self.name = Set(name.trim().to_owned());
///         }
///         Ok(self)
///     }
/// }
/// # fn main() {}
/// ```
///
/// # What it becomes
///
/// A module with a struct `Model` that derives `DeriveEntityModel`, a constant for each column, the enum `Relation`,
/// `Related`, and the implementations of `EntityTarget`, `SoftDelete` and `ActiveModelBehavior`, all of which can be
/// written by hand: the README of `pravel-orm` shows it. Write an entity by hand for what the attributes cannot say.
///
/// The fields are inside that module, where `Column`, `Entity`, `Model`, `ActiveModel`, `PrimaryKey` and `Relation`
/// are those of the table. For a type of your own with one of these names, write `self::Relation`. A path in a string,
/// as in `#[serde(with = "..")]`, is not changed: write it from `crate::`.
#[proc_macro_attribute]
pub fn entity(arguments: TokenStream, item: TokenStream) -> TokenStream {
    expand::expand(arguments.into(), item.into(), cfg!(feature = "openapi")).into()
}

/// Declares a repository with methods of your own (`Repository.extend`).
///
/// `#[repository(User, MainDb)]` takes the row of `#[entity]`, or the `Entity` of a table by hand, and the marker of
/// the database. With `soft_delete` behind them, the class is over `SoftDeleteRepository`.
///
/// Write a class when two services need the same query, or when a query is long enough to need a name. Otherwise
/// `Repository<User, MainDb>` in a service is enough, and so is `SoftDeleteRepository<Note, MainDb>` to hide deleted
/// rows.
///
/// ```
/// use pravel::{ModuleOptions, prelude::*};
/// use pravel_orm::{Database, OrmModule, OrmOptions, prelude::*};
///
/// #[entity("users")]
/// pub struct User {
///     #[primary_key]
///     pub id: i64,
///     pub active: bool,
/// }
///
/// /// The users.
/// #[repository(User, MainDb)]
/// impl UsersRepository {
///     /// Returns the users that are active.
///     pub async fn find_active() -> Result<Vec<User>> {
///         self.find(user::Active.eq(true)).await
///     }
/// }
///
/// #[injectable]
/// impl UsersService {
///     fn constructor(users: UsersRepository, db: Database<MainDb>);
///
///     /// Adds an active user, and returns all of them. Both in one transaction.
///     pub async fn add() -> Result<Vec<User>> {
///         self.db
///             .transaction(async |tx| {
///                 let users = self.users.with_transaction(tx);
///                 users.insert(user::ActiveModel { active: Set(true), ..Default::default() }).await?;
///                 users.find_active().await
///             })
///             .await
///     }
/// }
///
/// #[module(
///     imports = [OrmModule<MainDb>],
///     providers = [UsersRepository, UsersService],
///     exports = [UsersService],
/// )]
/// pub struct UsersModule;
///
/// /// The database.
/// pub struct MainDb;
///
/// impl ModuleOptions for MainDb {
///     type Options = OrmOptions;
///     type Imports = ();
///
///     async fn create((): ()) -> Result<OrmOptions> {
///         Ok(OrmOptions::new("sqlite::memory:").synchronize(|schema| schema.register(User)))
///     }
/// }
///
/// #[pravel::main]
/// async fn main() -> Result<()> {
///     let app = Factory::create_application_context::<UsersModule>().await?;
///     assert_eq!(app.get::<UsersService>().add().await?.len(), 1);
///     Ok(())
/// }
/// ```
///
/// - `UsersRepository` is a provider that needs `OrmModule<MainDb>` in the imports of its module, and nothing else.
///   `Repository<User, MainDb>` need not be listed.
/// - It has every method of `Repository`, through `Deref`. A method leaves out `&self`, as in `#[injectable]`.
/// - **`users.with_transaction(tx)` returns the same class in the transaction**: your methods, and those they call, run
///   there. Without it they use another connection, and are not rolled back.
/// - Queries of SeaORM go through `self.connection()`, which is the transaction when there is one.
/// - **It is no filter for every read.** A `find_all()` of yours that returns the rows of one tenant does not change
///   `find`, `count`, `find_one_by_id` and the others, which can still be called.
/// - With `soft_delete`, queries on `self.connection()` still see deleted rows: start them with
///   `Note::find_not_deleted()`. Updates change deleted rows too, and `delete_by_id`, `delete_by_id_or_fail` and
///   `delete_by` remove rows for good.
/// - In a test, override `UsersRepository` or `Database<MainDb>`. Overriding `Repository<User, MainDb>` does not reach
///   it.
///
/// # Methods with the name of one of `Repository`
///
/// In the block of the attribute, yours wins, in a transaction too. In a `find_all` of yours, `(**self).find_all()` is
/// the hidden one, and `self.find_all()` is itself: E0733 in an `async fn`, while another function compiles and never
/// ends. The methods of `Repository` never call yours: `find_and_count` does not use your `find`. **Write `pub`:**
/// where a private method cannot be seen, the call silently reaches the one of `Repository`. `with_transaction` is
/// taken.
///
/// # What does not belong in it
///
/// `constructor` and `new` are errors: another dependency would stay outside the transaction. Take it together with
/// this repository in a service. A transaction is begun in a service too.
///
/// `with_deleted()` returns the plain repository, without your methods. In a block that is generic over the connection
/// it does not exist, and neither does `find_one_by_with_lock`. Write a second, ordinary block, with `&self`:
/// `impl UsersRepository<DatabaseExecutor<'_>> { .. }` for the methods of a transaction. Its methods need names that
/// `Repository` does not have: on the other connection, and in the block of the attribute, a call with an equal name
/// silently reaches the one of `Repository`.
///
/// Outside the block, a constant or a function without `self` is `<UsersRepository>::PAGE`, with the brackets; inside
/// it is `Self::PAGE`. Lifecycle hooks and `#[cron]` go in blocks of their own with `#[injectable]`.
///
/// # What it becomes
///
/// `pub struct UsersRepository<C = DatabaseConnection>` around a `Repository<User, MainDb, C>`, with `Deref` to it,
/// `From` it, `Injectable`, `with_transaction`, and your methods in `impl<C: ConnectionTrait> UsersRepository<C>`. In a
/// test, `UsersRepository::from(db.repository())` makes one without a module.
#[proc_macro_attribute]
pub fn repository(arguments: TokenStream, item: TokenStream) -> TokenStream {
    repository::expand(arguments.into(), item.into()).into()
}
