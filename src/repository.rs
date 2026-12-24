//! The rows of one entity.

use std::{marker::PhantomData, sync::Arc};

use pravel::{Injectable, Result};
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DatabaseConnection, DatabaseExecutor, EntityTrait,
    IntoActiveModel, PaginatorTrait, PrimaryKeyTrait, QueryFilter, sea_query::IntoCondition,
};

use crate::{Database, Transaction, sql::Checked};

/// The rows of one entity (`Repository<User>`). List it in `providers`: `providers = [Repository<User, MainDb>]`.
/// `E` is the SeaORM `Entity` of the table, usually imported as `User`, and `O` the marker of its database.
/// `C` is where it sends its queries; it is only ever written by [`Repository::with_transaction`].
///
/// It holds a clone of the connection and no state: the same repository in two modules is two instances over one
/// pool.
///
/// SQLite and PostgreSQL have no unsigned integers: a method given a `u64` above `i64::MAX`, as a key, in a filter or
/// in a row, fails with `DbErr::TryIntoErr` and does not send the statement. A lookup of such a key is this error and
/// not `None`, as in plain SQL. SeaORM panics on such a value instead, so this does not cover the queries you run on
/// [`Repository::connection`].
pub struct Repository<E, O, C = DatabaseConnection> {
    connection: C,
    marker: PhantomData<fn() -> (E, O)>,
}

impl<E, O, C> Repository<E, O, C> {
    /// Creates a repository that sends its queries to `connection`.
    pub(crate) fn new(connection: C) -> Self {
        Self {
            connection,
            marker: PhantomData,
        }
    }
}

impl<E: EntityTrait, O: 'static> Injectable for Repository<E, O> {
    type Dependencies = (Arc<Database<O>>,);

    /// Takes the connection of the database. Never fails.
    async fn inject((database,): Self::Dependencies) -> Result<Self> {
        Ok(database.repository())
    }
}

impl<E: EntityTrait, O: 'static> Repository<E, O> {
    /// Returns this repository inside `tx` (`manager.withRepository`). Its queries run in the transaction.
    pub fn with_transaction<'t>(
        &self,
        tx: &'t Transaction<O>,
    ) -> Repository<E, O, DatabaseExecutor<'t>> {
        Repository::new(DatabaseExecutor::Transaction(tx.connection()))
    }
}

impl<E, O, C> Repository<E, O, C>
where
    E: EntityTrait,
    O: 'static,
    C: ConnectionTrait,
{
    /// Returns where the queries go, for those of SeaORM: `User::find().order_by_asc(..).all(users.connection())`.
    ///
    /// Their values are not checked: on SQLite and PostgreSQL, a `u64` above `i64::MAX` makes them panic.
    pub fn connection(&self) -> &C {
        &self.connection
    }

    /// Returns the connection that the methods of the repository use, which refuses what would panic.
    fn checked(&self) -> Checked<'_, C> {
        Checked(&self.connection)
    }

    /// Returns every row (`find()`). Fails when the database does, as all methods here.
    pub async fn find(&self) -> Result<Vec<E::Model>> {
        Ok(E::find().all(&self.checked()).await?)
    }

    /// Returns the rows that match (`findBy`).
    pub async fn find_by(&self, filter: impl IntoCondition) -> Result<Vec<E::Model>> {
        Ok(E::find().filter(filter).all(&self.checked()).await?)
    }

    /// Returns one row that matches, or `None` (`findOneBy`).
    pub async fn find_one_by(&self, filter: impl IntoCondition) -> Result<Option<E::Model>> {
        Ok(E::find().filter(filter).one(&self.checked()).await?)
    }

    /// Returns the row with this primary key, or `None` (`findOneBy({ id })`).
    pub async fn find_one_by_id(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    ) -> Result<Option<E::Model>> {
        Ok(E::find_by_id(id).one(&self.checked()).await?)
    }

    /// Counts the rows (`count`).
    pub async fn count(&self) -> Result<u64>
    where
        E::Model: Sync,
    {
        Ok(E::find().count(&self.checked()).await?)
    }

    /// Counts the rows that match (`countBy`).
    pub async fn count_by(&self, filter: impl IntoCondition) -> Result<u64>
    where
        E::Model: Sync,
    {
        Ok(E::find().filter(filter).count(&self.checked()).await?)
    }

    /// Inserts a row and returns it with what the database filled in (`insert`, and `save` of a new row). Takes a
    /// model, an active model, or a DTO with `#[derive(DeriveIntoActiveModel)]`.
    pub async fn insert(&self, row: impl IntoActiveModel<E::ActiveModel>) -> Result<E::Model>
    where
        E::Model: IntoActiveModel<E::ActiveModel>,
        E::ActiveModel: Send,
    {
        Ok(row.into_active_model().insert(&self.checked()).await?)
    }

    /// Writes the fields that are `Set` to the row of the same key, and returns it (`update`). Fails with
    /// `DbErr::RecordNotUpdated` or `RecordNotFound` when there is no such row.
    ///
    /// It takes an active model and not a model, on purpose: a model turned into an active model has only
    /// `Unchanged` fields, and SeaORM then sends no `UPDATE` and reports success. Change the fields that differ:
    ///
    /// ```no_run
    /// # use pravel_orm::{Repository, prelude::*};
    /// # mod user { use pravel_orm::prelude::*;
    /// #   #[derive(Clone, Debug, PartialEq, DeriveEntityModel)] #[sea_orm(table_name = "users")]
    /// #   pub struct Model { #[sea_orm(primary_key)] pub id: i64, pub name: String }
    /// #   #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)] pub enum Relation {}
    /// #   impl ActiveModelBehavior for ActiveModel {} }
    /// # struct Main;
    /// # async fn run(users: Repository<user::Entity, Main>, user: user::Model) -> pravel::Result<()> {
    /// let mut user = user.into_active_model();
    /// user.name = Set("Eve".to_owned());
    /// users.update(user).await?;
    /// # Ok(()) }
    /// ```
    pub async fn update(&self, row: E::ActiveModel) -> Result<E::Model>
    where
        E::Model: IntoActiveModel<E::ActiveModel>,
        E::ActiveModel: Send,
    {
        Ok(row.update(&self.checked()).await?)
    }

    /// Deletes the row with this primary key (`delete(id)`). Returns whether there was one.
    pub async fn delete_by_id(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    ) -> Result<bool> {
        let deleted = E::delete_by_id(id).exec(&self.checked()).await?;
        Ok(deleted.rows_affected > 0)
    }

    /// Deletes the rows that match (`delete({ .. })`). Returns how many.
    pub async fn delete_by(&self, filter: impl IntoCondition) -> Result<u64> {
        let deleted = E::delete_many()
            .filter(filter)
            .exec(&self.checked())
            .await?;
        Ok(deleted.rows_affected)
    }
}
