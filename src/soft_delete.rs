//! Rows that are marked as deleted instead of removed, and the repository that does not read them.

use pravel::Result;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, DatabaseExecutor, DbBackend,
    EntityTrait, Iterable, PrimaryKeyToColumn, PrimaryKeyTrait, QueryFilter, Select,
    sea_query::{Expr, IntoCondition, IntoValueTuple, SimpleExpr},
};

use crate::{Database, EntityTarget, Repository, Transaction, repository::no_row};

/// An entity with a column that marks a row as deleted (`@DeleteDateColumn()`). It makes
/// [`SoftDeleteRepository`] available for the entity:
///
/// `impl SoftDelete for Entity { const DELETED_AT: Column = Column::DeletedAt; }`
///
/// The column is a time that can be `NULL`: `pub deleted_at: Option<ChronoDateTimeUtc>`. `NULL` means not deleted.
///
/// SQLite compares times as text, as sqlx writes them: bind a value of the type of the column, and prefer
/// `ChronoDateTimeUtc` (for `ChronoDateTimeWithTimeZone`, bind the offset zero). Do not use a `ChronoDateTimeLocal`
/// column for soft delete on SQLite: its texts hold the local offset, which changes, as with daylight saving, and then
/// `delete_by(DeletedAt.lt(..))` can remove rows deleted after the limit. A `time::OffsetDateTime` does not order two
/// times within one second.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no column for soft delete",
    label = "this entity does not implement `SoftDelete`",
    note = "mark a field with `#[delete_date]`, or write `impl SoftDelete for {Self} {{ const DELETED_AT: Column = Column::DeletedAt; }}`, or use `Repository`"
)]
pub trait SoftDelete: EntityTrait {
    /// The column with the time of the deletion.
    const DELETED_AT: Self::Column;

    /// Starts a query of SeaORM for the rows that are not deleted. Use it where no repository hides them, in place of
    /// `find_all()` of a row or `find()` of an entity: `orders.load_many(OrderItem::find_not_deleted(), db)`. TypeORM
    /// does this by itself in `find`.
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
/// Writes do not look at the mark: `update`, `update_by`, `update_by_id`, `increment`, `decrement`, `upsert` and `save`
/// change deleted rows too, and `delete_by`, `delete_by_id` and `delete_by_id_or_fail` remove rows for good.
pub type SoftDeleteRepository<Target, O, C = DatabaseConnection> =
    Repository<Target, O, C, LiveRows>;

/// Returns the condition for the row with the primary key `id`.
fn key_is<E: EntityTrait>(id: <E::PrimaryKey as PrimaryKeyTrait>::ValueType) -> Condition {
    E::PrimaryKey::iter()
        .zip(id.into_value_tuple())
        .fold(Condition::all(), |condition, (key, value)| {
            condition.add(key.into_column().eq(value))
        })
}

/// Returns the time that marks a row as deleted: that of the database.
///
/// SQLite compares times as text, and `CURRENT_TIMESTAMP` is not the text that the driver binds for every type of
/// column: there, such a column gets the time of this process, where the database runs, as a value of its type.
// Without a type of time there is nothing to decide.
#[cfg_attr(
    not(any(feature = "with-chrono", feature = "with-time")),
    allow(unused_variables, clippy::extra_unused_type_parameters)
)]
fn deletion_time<E: SoftDelete>(backend: DbBackend) -> SimpleExpr {
    #[cfg(any(feature = "with-chrono", feature = "with-time"))]
    if backend == DbBackend::Sqlite {
        use sea_orm::{ModelTrait, prelude::*, sea_query::ArrayType};

        let now = std::time::SystemTime::now();
        match <E::Model as ModelTrait>::get_value_type(E::DELETED_AT) {
            #[cfg(feature = "with-chrono")]
            ArrayType::ChronoDateTimeUtc => return Expr::value(ChronoDateTimeUtc::from(now)),
            #[cfg(feature = "with-chrono")]
            ArrayType::ChronoDateTimeLocal => return Expr::value(ChronoDateTimeLocal::from(now)),
            #[cfg(feature = "with-chrono")]
            ArrayType::ChronoDateTimeWithTimeZone => {
                return Expr::value(ChronoDateTimeUtc::from(now).fixed_offset());
            }
            #[cfg(feature = "with-time")]
            ArrayType::TimeDateTimeWithTimeZone => {
                return Expr::value(TimeDateTimeWithTimeZone::from(now));
            }
            #[cfg(feature = "with-time")]
            ArrayType::TimeDateTime => {
                let utc = TimeDateTimeWithTimeZone::from(now);
                return Expr::value(TimeDateTime::new(utc.date(), utc.time()));
            }
            // A `chrono::NaiveDateTime` is bound as `CURRENT_TIMESTAMP` writes it.
            _ => {}
        }
    }
    Expr::current_timestamp()
}

impl<Target, E, O, C> Repository<Target, O, C, LiveRows>
where
    Target: EntityTarget<Entity = E>,
    E: SoftDelete,
    O: 'static,
    C: ConnectionTrait,
{
    /// Marks the row with this primary key as deleted, with the time of the database (`softDelete(id)`). Returns whether
    /// it did: `false` when there is no such row or it was deleted before. The hooks of `ActiveModelBehavior` do not
    /// run. Fails when the database does.
    ///
    /// On SQLite the time is that of this process, where the database runs, except for a
    /// `chrono::NaiveDateTime` column.
    pub async fn soft_delete_by_id(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    ) -> Result<bool> {
        Ok(self.soft_delete_by(key_is::<E>(id.into())).await? > 0)
    }

    /// Marks the row with this primary key as deleted, which must be there and not deleted: for a handler, where a
    /// missing row is a 404. Use [`soft_delete_by_id`](Self::soft_delete_by_id) when it is fine.
    ///
    /// Fails with `DbErr::RecordNotFound` when it marked no row, also for a row that was deleted before, which keeps its
    /// time; [`OrmExceptionFilter`](crate::OrmExceptionFilter) answers with 404. Fails when the database does.
    ///
    /// ```no_run
    /// # use pravel_orm::{SoftDelete, SoftDeleteRepository, prelude::*};
    /// # mod user { use pravel_orm::prelude::*;
    /// #   #[derive(Clone, Debug, PartialEq, DeriveEntityModel)] #[sea_orm(table_name = "users")]
    /// #   pub struct Model { #[sea_orm(primary_key)] pub id: i64, pub deleted_at: Option<String> }
    /// #   #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)] pub enum Relation {}
    /// #   impl ActiveModelBehavior for ActiveModel {} }
    /// # impl SoftDelete for user::Entity { const DELETED_AT: user::Column = user::Column::DeletedAt; }
    /// # struct Main;
    /// # async fn run(users: SoftDeleteRepository<user::Entity, Main>) -> pravel::Result<()> {
    /// users.soft_delete_by_id_or_fail(1).await?;
    /// # Ok(()) }
    /// ```
    pub async fn soft_delete_by_id_or_fail(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    ) -> Result<()> {
        if self.soft_delete_by_id(id).await? {
            Ok(())
        } else {
            Err(no_row::<E>().into())
        }
    }

    /// Marks the rows that match as deleted, with the time of the database (`softDelete({ .. })`). Returns how many. A
    /// row that was deleted before keeps its time and is not counted. The hooks of `ActiveModelBehavior` do not run.
    /// Fails when the database does.
    ///
    /// On SQLite the time is that of this process, where the database runs, except for a
    /// `chrono::NaiveDateTime` column.
    pub async fn soft_delete_by(&self, filter: impl IntoCondition) -> Result<u64> {
        let live = Condition::all()
            .add(filter.into_condition())
            .add(E::DELETED_AT.is_null());
        let now = deletion_time::<E>(self.connection().get_database_backend());
        self.write_column(live, E::DELETED_AT, now).await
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

impl<Target: EntityTarget<Entity: SoftDelete>, O: 'static>
    Repository<Target, O, DatabaseConnection, LiveRows>
{
    /// Returns the repository that also reads deleted rows (`withDeleted: true`):
    /// `users.with_deleted().find_one_by_id(id)`. For the deleted ones only, add `DeletedAt.is_not_null()` to the filter.
    pub fn with_deleted(&self) -> Repository<Target, O> {
        Repository::new(self.connection().clone())
    }
}

impl<Target: EntityTarget<Entity: SoftDelete>, O: 'static>
    Repository<Target, O, DatabaseExecutor<'_>, LiveRows>
{
    /// Returns the repository that also reads deleted rows (`withDeleted: true`), in the same transaction.
    pub fn with_deleted(&self) -> Repository<Target, O, DatabaseExecutor<'_>> {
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
    /// Returns a repository that hides deleted rows and was not injected (`getRepository`). `repository::<Target>()`
    /// shows them.
    pub fn soft_delete_repository<Target: EntityTarget<Entity: SoftDelete>>(
        &self,
    ) -> SoftDeleteRepository<Target, O> {
        Repository::new(self.connection().clone())
    }
}

impl<O> Transaction<O> {
    /// Returns the repository of `Target` in this transaction that hides deleted rows (`manager.getRepository`).
    /// `repository::<Target>()` shows them.
    pub fn soft_delete_repository<Target: EntityTarget<Entity: SoftDelete>>(
        &self,
    ) -> SoftDeleteRepository<Target, O, DatabaseExecutor<'_>> {
        Repository::new(DatabaseExecutor::Transaction(self.connection()))
    }
}
