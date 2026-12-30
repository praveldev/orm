//! `#[entity]`: declares a table and the type of its rows, as a syntax shell over the derives of SeaORM.
//!
//! Use it through `pravel-orm`, which re-exports it. The generated code refers to `::pravel_orm` only.

mod errors;
mod expand;
mod names;
mod parse;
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
///     let by_name = User::find().filter(user::Column::Name.eq("Ada"));
///     let notes = ada.find_related(Note);
/// }
/// ```
///
/// `User` is the row. It is what a repository is asked for, `Repository<User, MainDb>`, and as a value it is the
/// entity of SeaORM: `schema.register(User)`. The module `user` beside it has `Column`, `ActiveModel`, `Entity`,
/// `PrimaryKey` and `Relation`. Another file imports both: `use crate::user_entity::{User, user};`.
///
/// **`find`, `find_by_id`, `find_related`, joins and `Repository<Note, _>` return deleted rows too**, unlike `find` of
/// TypeORM: a `#[delete_date]` alone hides nothing. `Note::find_not_deleted()` and `SoftDeleteRepository<Note, _>` leave
/// them out. `delete_by_id`, `.delete(db)` of SeaORM and `on_delete = Cascade` remove rows for good.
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
/// | `#[sea_orm(schema_name = "app")]` below it | the schema. A dot in the name of the table is an error |
///
/// The struct is at the level of a module, not inside a function. `Clone`, `Debug` and `PartialEq` are derived. Write
/// other derives **below** `#[entity]`. Functions of your own cannot be called `find`, `find_by_id` or, with a
/// `#[delete_date]`, `find_not_deleted`.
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
/// | `#[belongs_to(User, to = id, on_delete = Cascade, on_update = Cascade)]` | `@ManyToOne`, and `@OneToMany` on the other side; only the target is required |
/// | `#[belongs_to(User, related = false)]` | the relation without `find_related` |
/// | `#[sea_orm(column_name = "..", column_type = "..", default_value = ..)]` | `@Column({ .. })`: every setting of SeaORM |
///
/// The database generates integer keys only: set the value of a key of type `String` or `Uuid`. `ChronoDateTimeUtc`
/// needs the cargo feature `with-chrono` of `pravel-orm`. `SetNull` needs a field of type `Option<..>`.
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
/// A module with a struct `Model` that derives `DeriveEntityModel`, the enum `Relation`, `Related`, and the
/// implementations of `EntityTarget`, `SoftDelete` and `ActiveModelBehavior`, all of which can be written by hand: the
/// README of `pravel-orm` shows it. Write an entity by hand for what the attributes cannot say.
///
/// The fields are inside that module, where `Column`, `Entity`, `Model`, `ActiveModel`, `PrimaryKey` and `Relation`
/// are those of the table. For a type of your own with one of these names, write `self::Relation`. A path in a string,
/// as in `#[serde(with = "..")]`, is not changed: write it from `crate::`.
#[proc_macro_attribute]
pub fn entity(arguments: TokenStream, item: TokenStream) -> TokenStream {
    expand::expand(arguments.into(), item.into()).into()
}
