//! Rows that are marked as deleted instead of removed, and the repository that does not read them.

use pravel::Result;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, DatabaseExecutor, EntityTrait,
    Iterable, PrimaryKeyToColumn, PrimaryKeyTrait, QueryFilter, Select,
    sea_query::{Expr, IntoCondition, IntoValueTuple},
};

use crate::{Database, Repository, Transaction};

/// An entity with a column that marks a row as deleted (`@DeleteDateColumn()`). It makes
/// [`SoftDeleteRepository`] available for the entity:
///
/// `impl SoftDelete for Entity { const DELETED_AT: Column = Column::DeletedAt; }`
///
/// The column is a time that can be `NULL`: `pub deleted_at: Option<ChronoDateTimeUtc>`. `NULL` means not deleted.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no column for soft delete",
    label = "this entity does not implement `SoftDelete`",
    note = "write `impl SoftDelete for {Self} {{ const DELETED_AT: Column = Column::DeletedAt; }}`, or use `Repository`"
)]
pub trait SoftDelete: EntityTrait {
    /// The column with the time of the deletion.
    const DELETED_AT: Self::Column;

    /// Starts a query of SeaORM for the rows that are not deleted. Use it in place of `find()` where no repository
    /// hides them: `orders.load_many(OrderItem::find_not_deleted(), db)`. TypeORM does this by itself in `find`.
    fn find_not_deleted() -> Select<Self> {
        Self::find().filter(Self::DELETED_AT.is_null())
    }
}

/// Keeps [`RowScope`] to the types of this module.
mod sealed {
    /// Implemented for the types that [`RowScope`](super::RowScope) is implemented for.
    pub trait Sealed {}

    impl Sealed for super::AllRows {}
    impl Sealed for super::LiveRows {}
}

/// Which rows a repository reads. Implemented by [`AllRows`] and [`LiveRows`]. Sealed.
pub trait RowScope<E: EntityTrait>: sealed::Sealed + 'static {
    /// Adds the condition of the scope to `select`. Corresponds to `withDeleted` of TypeORM.
    #[doc(hidden)]
    fn scope(select: Select<E>) -> Select<E>;
}

/// Every row: the scope of [`Repository`] unless it says otherwise (`withDeleted: true`).
pub struct AllRows;

/// The rows that are not deleted: the scope of [`SoftDeleteRepository`].
pub struct LiveRows;

impl<E: EntityTrait> RowScope<E> for AllRows {
    /// Returns `select` as it is, as TypeORM does with `withDeleted: true`.
    fn scope(select: Select<E>) -> Select<E> {
        select
    }
}

impl<E: SoftDelete> RowScope<E> for LiveRows {
    /// Leaves out the deleted rows, as TypeORM does for an entity with `@DeleteDateColumn()`.
    fn scope(select: Select<E>) -> Select<E> {
        select.filter(E::DELETED_AT.is_null())
    }
}

/// A [`Repository`] that hides deleted rows from every read, for an entity that implements [`SoftDelete`]. List it in
/// `providers` and ask for it as for a `Repository`: `providers = [SoftDeleteRepository<User, MainDb>]`.
///
/// Writes do not look at the mark: `update`, `update_by`, `increment`, `decrement`, `upsert` and `save` change deleted
/// rows too, and `delete_by` and `delete_by_id` remove rows for good.
pub type SoftDeleteRepository<E, O, C = DatabaseConnection> = Repository<E, O, C, LiveRows>;

/// Returns the condition for the row with the primary key `id`.
fn key_is<E: EntityTrait>(id: <E::PrimaryKey as PrimaryKeyTrait>::ValueType) -> Condition {
    E::PrimaryKey::iter()
        .zip(id.into_value_tuple())
        .fold(Condition::all(), |condition, (key, value)| {
            condition.add(key.into_column().eq(value))
        })
}

impl<E, O, C> Repository<E, O, C, LiveRows>
where
    E: SoftDelete,
    O: 'static,
    C: ConnectionTrait,
{
    /// Marks the row with this primary key as deleted, with the time of the database (`softDelete(id)`). Returns whether
    /// it did: `false` when there is no such row or it was deleted before. The hooks of `ActiveModelBehavior` do not
    /// run. Fails when the database does.
    pub async fn soft_delete_by_id(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    ) -> Result<bool> {
        Ok(self.soft_delete_by(key_is::<E>(id.into())).await? > 0)
    }

    /// Marks the rows that match as deleted, with the time of the database (`softDelete({ .. })`). Returns how many. A
    /// row that was deleted before keeps its time and is not counted. The hooks of `ActiveModelBehavior` do not run.
    /// Fails when the database does.
    pub async fn soft_delete_by(&self, filter: impl IntoCondition) -> Result<u64> {
        let live = Condition::all()
            .add(filter.into_condition())
            .add(E::DELETED_AT.is_null());
        self.write_column(live, E::DELETED_AT, Expr::current_timestamp())
            .await
    }

    /// Brings back the deleted row with this primary key (`restore(id)`). Returns whether it did: `false` when there is
    /// no such row or it is not deleted. The hooks of `ActiveModelBehavior` do not run. Fails when the database does.
    pub async fn restore_by_id(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    ) -> Result<bool> {
        Ok(self.restore_by(key_is::<E>(id.into())).await? > 0)
    }

    /// Brings back the deleted rows that match (`restore({ .. })`). Returns how many. The hooks of
    /// `ActiveModelBehavior` do not run. Fails when the database does.
    pub async fn restore_by(&self, filter: impl IntoCondition) -> Result<u64> {
        let deleted = Condition::all()
            .add(filter.into_condition())
            .add(E::DELETED_AT.is_not_null());
        self.write_column(deleted, E::DELETED_AT, Expr::null())
            .await
    }
}

impl<E: SoftDelete, O: 'static> Repository<E, O, DatabaseConnection, LiveRows> {
    /// Returns the repository that also reads deleted rows (`withDeleted: true`):
    /// `users.with_deleted().find_one_by_id(id)`. For the deleted ones only, add `DeletedAt.is_not_null()` to the filter.
    pub fn with_deleted(&self) -> Repository<E, O> {
        Repository::new(self.connection().clone())
    }
}

impl<E: SoftDelete, O: 'static> Repository<E, O, DatabaseExecutor<'_>, LiveRows> {
    /// Returns the repository that also reads deleted rows (`withDeleted: true`), in the same transaction.
    pub fn with_deleted(&self) -> Repository<E, O, DatabaseExecutor<'_>> {
        Repository::new(match self.connection() {
            DatabaseExecutor::Connection(connection) => DatabaseExecutor::Connection(connection),
            DatabaseExecutor::Transaction(transaction) => {
                DatabaseExecutor::Transaction(transaction)
            }
            DatabaseExecutor::OwnedTransaction(transaction) => {
                DatabaseExecutor::Transaction(transaction)
            }
        })
    }
}

impl<O: 'static> Database<O> {
    /// Returns a repository that hides deleted rows and was not injected (`getRepository`). `repository::<E>()` shows
    /// them.
    pub fn soft_delete_repository<E: SoftDelete>(&self) -> SoftDeleteRepository<E, O> {
        Repository::new(self.connection().clone())
    }
}

impl<O> Transaction<O> {
    /// Returns the repository of `E` in this transaction that hides deleted rows (`manager.getRepository`).
    /// `repository::<E>()` shows them.
    pub fn soft_delete_repository<E: SoftDelete>(
        &self,
    ) -> SoftDeleteRepository<E, O, DatabaseExecutor<'_>> {
        Repository::new(DatabaseExecutor::Transaction(self.connection()))
    }
}
