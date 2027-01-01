//! The rows of one entity.

use std::{marker::PhantomData, sync::Arc};

use pravel::{Injectable, Result};
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DatabaseConnection, DatabaseExecutor, DbErr, EntityTrait,
    IntoActiveModel, PaginatorTrait, PartialModelTrait, PrimaryKeyTrait, QueryFilter, QuerySelect,
    SelectExt,
    sea_query::{IntoCondition, LockType},
};

use crate::{AllRows, Database, EntityTarget, FindOptions, RowScope, Transaction, sql::Checked};

/// Names the types that a repository only knows about, without owning a value of them.
type Marker<Target, O, S> = PhantomData<fn() -> (Target, O, S)>;

/// How a row is locked until the end of the transaction (`lock: { mode }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LockMode {
    /// Others can read and lock it in the same way, but not change it (`pessimistic_read`, `FOR SHARE`).
    PessimisticRead,
    /// Nobody else can lock or change it (`pessimistic_write`, `FOR UPDATE`).
    PessimisticWrite,
}

/// Returns the error of a lookup that found no row of `E`. It names the table and no value of the filter.
pub(crate) fn no_row<E: EntityTrait>() -> DbErr {
    DbErr::RecordNotFound(format!("no row of `{}` matches", E::default().table_name()))
}

/// The rows of one entity (`Repository<User>`). List it in `providers`: `providers = [Repository<User, MainDb>]`.
/// `Target` is an [`EntityTarget`]: the SeaORM `Entity` of the table, usually imported as `User`, or a row type that
/// implements the trait. `O` is the marker of its database.
/// `C` is where it sends its queries: the database, or the transaction of [`Repository::with_transaction`]. Code names it
/// only in a class of its own, which [`macro@crate::repository`] writes.
///
/// It holds a clone of the connection and no state: the same repository in two modules is two instances over one
/// pool.
///
/// SQLite and PostgreSQL have no unsigned integers: a method given a `u64` above `i64::MAX`, as a key, in a filter or
/// in a row, fails with `DbErr::TryIntoErr` and does not send the statement. A lookup of such a key is this error and
/// not `None`, as in plain SQL. SeaORM panics on such a value instead, so this does not cover the queries you run on
/// [`Repository::connection`].
///
/// `S` says which rows the reads see: all of them, unless it is a
/// [`SoftDeleteRepository`](crate::SoftDeleteRepository).
pub struct Repository<Target, O, C = DatabaseConnection, S = AllRows> {
    connection: C,
    marker: Marker<Target, O, S>,
}

impl<Target, O, C, S> Repository<Target, O, C, S> {
    /// Creates a repository that sends its queries to `connection`.
    pub(crate) fn new(connection: C) -> Self {
        Self {
            connection,
            marker: PhantomData,
        }
    }
}

impl<Target, E, O, S> Injectable for Repository<Target, O, DatabaseConnection, S>
where
    Target: EntityTarget<Entity = E>,
    E: EntityTrait,
    O: 'static,
    S: RowScope<E>,
{
    type Dependencies = (Arc<Database<O>>,);

    /// Takes the connection of the database. Never fails.
    async fn inject((database,): Self::Dependencies) -> Result<Self> {
        Ok(Repository::new(database.connection().clone()))
    }
}

impl<Target, E, O, S> Repository<Target, O, DatabaseConnection, S>
where
    Target: EntityTarget<Entity = E>,
    E: EntityTrait,
    O: 'static,
    S: RowScope<E>,
{
    /// Returns this repository inside `tx` (`manager.withRepository`). Its queries run in the transaction.
    pub fn with_transaction<'t>(
        &self,
        tx: &'t Transaction<O>,
    ) -> Repository<Target, O, DatabaseExecutor<'t>, S> {
        Repository::new(DatabaseExecutor::Transaction(tx.connection()))
    }
}

impl<Target, E, O, C, S> Repository<Target, O, C, S>
where
    Target: EntityTarget<Entity = E>,
    E: EntityTrait,
    O: 'static,
    C: ConnectionTrait,
    S: RowScope<E>,
{
    /// Returns where the queries go, for those of SeaORM: `User::find().order_by_asc(..).all(users.connection())`.
    ///
    /// Their values are not checked: on SQLite and PostgreSQL, a `u64` above `i64::MAX` makes them panic.
    pub fn connection(&self) -> &C {
        &self.connection
    }

    /// Returns the connection that the methods of the repository use, which refuses what would panic.
    pub(crate) fn checked(&self) -> Checked<'_, C> {
        Checked(&self.connection)
    }

    /// Returns the rows that match (`find({ where })`, `findBy`): `orders.find(order::UserId.eq(id))`. Every row is
    /// [`find_all`](Self::find_all). Fails when the database does, as all methods here.
    pub async fn find(&self, condition: impl IntoCondition) -> Result<Vec<E::Model>> {
        Ok(S::scope(E::find())
            .filter(condition)
            .all(&self.checked())
            .await?)
    }

    /// Returns one row that matches, or `None` (`findOne({ where })`, `findOneBy`). When several match, the database
    /// decides which: for an order, use [`find_one_with`](Self::find_one_with).
    pub async fn find_one(&self, condition: impl IntoCondition) -> Result<Option<E::Model>> {
        Ok(S::scope(E::find())
            .filter(condition)
            .one(&self.checked())
            .await?)
    }

    /// Returns every row (`find()`).
    pub async fn find_all(&self) -> Result<Vec<E::Model>> {
        Ok(S::scope(E::find()).all(&self.checked()).await?)
    }

    /// The same as [`find`](Self::find), which is the name to use.
    pub async fn find_by(&self, filter: impl IntoCondition) -> Result<Vec<E::Model>> {
        self.find(filter).await
    }

    /// The same as [`find_one`](Self::find_one), which is the name to use.
    pub async fn find_one_by(&self, filter: impl IntoCondition) -> Result<Option<E::Model>> {
        self.find_one(filter).await
    }

    /// Returns the row with this primary key, or `None` (`findOneBy({ id })`).
    pub async fn find_one_by_id(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    ) -> Result<Option<E::Model>> {
        Ok(S::scope(E::find_by_id(id)).one(&self.checked()).await?)
    }

    /// Counts the rows (`count`).
    pub async fn count(&self) -> Result<u64>
    where
        E::Model: Sync,
    {
        Ok(S::scope(E::find()).count(&self.checked()).await?)
    }

    /// Counts the rows that match (`countBy`).
    pub async fn count_by(&self, filter: impl IntoCondition) -> Result<u64>
    where
        E::Model: Sync,
    {
        Ok(S::scope(E::find())
            .filter(filter)
            .count(&self.checked())
            .await?)
    }

    /// Returns the rows that `options` describe (`find({ where, order, skip, take })`).
    pub async fn find_with(&self, options: FindOptions<E>) -> Result<Vec<E::Model>> {
        Ok(S::scope(options.into_select()).all(&self.checked()).await?)
    }

    /// Returns the first row that `options` describe, or `None` (`findOne({ where, order })`). `take` has no effect.
    pub async fn find_one_with(&self, options: FindOptions<E>) -> Result<Option<E::Model>> {
        Ok(S::scope(options.into_select()).one(&self.checked()).await?)
    }

    /// Returns the rows that `options` describe, and how many match without `skip` and `take` (`findAndCount`). These
    /// are two queries: a row that is written between them can make them differ. In a transaction of the isolation
    /// level `RepeatableRead` they agree.
    pub async fn find_and_count(&self, options: FindOptions<E>) -> Result<(Vec<E::Model>, u64)>
    where
        E::Model: Sync,
    {
        let matching = S::scope(options.matching());
        let rows = self.find_with(options).await?;
        let count = matching.count(&self.checked()).await?;
        Ok((rows, count))
    }

    /// Reads only the columns that `T` has (`select`). `T` derives `DerivePartialModel` with
    /// `#[sea_orm(entity = "Entity")]`; a field that is no column of the entity does not compile. Fails when a column
    /// does not fit its field.
    pub async fn find_as<T: PartialModelTrait>(&self, options: FindOptions<E>) -> Result<Vec<T>> {
        let select = S::scope(options.into_select()).into_partial_model::<T>();
        Ok(select.all(&self.checked()).await?)
    }

    /// Like [`find_as`](Self::find_as) for the first row, or `None` (`findOne({ select })`). `take` has no effect.
    pub async fn find_one_as<T: PartialModelTrait>(
        &self,
        options: FindOptions<E>,
    ) -> Result<Option<T>> {
        let select = S::scope(options.into_select()).into_partial_model::<T>();
        Ok(select.one(&self.checked()).await?)
    }

    /// Returns one row that matches (`findOneOrFail`). Fails with `DbErr::RecordNotFound` without one, which
    /// [`OrmExceptionFilter`](crate::OrmExceptionFilter) answers with 404.
    pub async fn find_one_or_fail(&self, condition: impl IntoCondition) -> Result<E::Model> {
        let found = self.find_one(condition).await?;
        Ok(found.ok_or_else(no_row::<E>)?)
    }

    /// The same as [`find_one_or_fail`](Self::find_one_or_fail), which is the name to use.
    pub async fn find_one_by_or_fail(&self, filter: impl IntoCondition) -> Result<E::Model> {
        self.find_one_or_fail(filter).await
    }

    /// Returns the row with this primary key (`findOneByOrFail({ id })`). Fails with `DbErr::RecordNotFound` without
    /// one, which [`OrmExceptionFilter`](crate::OrmExceptionFilter) answers with 404.
    pub async fn find_one_by_id_or_fail(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    ) -> Result<E::Model> {
        let found = self.find_one_by_id(id).await?;
        Ok(found.ok_or_else(no_row::<E>)?)
    }

    /// Says whether a row matches (`existsBy`). Reads no row.
    pub async fn exists_by(&self, filter: impl IntoCondition) -> Result<bool> {
        Ok(S::scope(E::find())
            .filter(filter)
            .exists(&self.checked())
            .await?)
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

    /// Deletes the row with this primary key, which must be there (`delete(id)` with a check of `affected`): for a
    /// handler, where a missing row is a 404. Use [`delete_by_id`](Self::delete_by_id) when it is fine.
    ///
    /// Fails with `DbErr::RecordNotFound` without one, which [`OrmExceptionFilter`](crate::OrmExceptionFilter) answers
    /// with 404, and when the database does.
    ///
    /// ```no_run
    /// # use pravel_orm::{Repository, prelude::*};
    /// # mod user { use pravel_orm::prelude::*;
    /// #   #[derive(Clone, Debug, PartialEq, DeriveEntityModel)] #[sea_orm(table_name = "users")]
    /// #   pub struct Model { #[sea_orm(primary_key)] pub id: i64, pub name: String }
    /// #   #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)] pub enum Relation {}
    /// #   impl ActiveModelBehavior for ActiveModel {} }
    /// # struct Main;
    /// # async fn run(users: Repository<user::Entity, Main>) -> pravel::Result<()> {
    /// users.delete_by_id_or_fail(1).await?;
    /// # Ok(()) }
    /// ```
    pub async fn delete_by_id_or_fail(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    ) -> Result<()> {
        if self.delete_by_id(id).await? {
            Ok(())
        } else {
            Err(no_row::<E>().into())
        }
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

impl<Target, E, O, S> Repository<Target, O, DatabaseExecutor<'_>, S>
where
    Target: EntityTarget<Entity = E>,
    E: EntityTrait,
    O: 'static,
    S: RowScope<E>,
{
    /// Returns one row that matches and locks it until the transaction ends, or `None`
    /// (`findOne({ where, lock: { mode } })`). Waits while another transaction holds the lock. It exists only on a
    /// repository inside a transaction, because a lock outside of one ends with the statement.
    ///
    /// SQLite has no locks of rows: there it reads the row as [`find_one`](Self::find_one) does.
    pub async fn find_one_by_with_lock(
        &self,
        filter: impl IntoCondition,
        mode: LockMode,
    ) -> Result<Option<E::Model>> {
        let lock = match mode {
            LockMode::PessimisticRead => LockType::Share,
            LockMode::PessimisticWrite => LockType::Update,
        };
        let select = S::scope(E::find()).filter(filter).lock(lock);
        Ok(select.one(&self.checked()).await?)
    }
}
