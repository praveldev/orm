//! The methods of [`Repository`] that write several rows or decide what to write.

use pravel::Result;
use sea_orm::{
    ActiveModelTrait, ActiveValue, ColumnTrait, Condition, ConnectionTrait, DbErr, EntityTrait,
    IdenStatic, IntoActiveModel, Iterable, ModelTrait, PrimaryKeyToColumn, PrimaryKeyTrait,
    QueryFilter, Value,
    sea_query::{Expr, ExprTrait, IntoCondition, IntoValueTuple, OnConflict, SimpleExpr},
};

use crate::{EntityTarget, Repository, RowScope, repository::no_row};

/// Says whether `column` is part of the primary key.
fn is_key<E: EntityTrait>(column: E::Column) -> bool {
    E::PrimaryKey::from_column(column).is_some()
}

/// Returns the condition for the row with the key of `row`, or `None` when a column of the key is `NotSet`.
fn same_key<E: EntityTrait>(row: &E::ActiveModel) -> Option<Condition> {
    let mut condition = Condition::all();
    for key in E::PrimaryKey::iter() {
        let column = key.into_column();
        condition = condition.add(column.eq(row.get(column).into_value()?));
    }
    Some(condition)
}

/// Returns `found` with the fields of `row` that differ from it set. Of a `row` with a `Set` field only those count;
/// otherwise all of them do. Fails when a value does not fit its field.
fn changes<E>(found: &E::Model, row: &E::ActiveModel) -> Result<E::ActiveModel, DbErr>
where
    E: EntityTrait,
    E::Model: IntoActiveModel<E::ActiveModel>,
{
    let fields = || E::Column::iter().filter(|column| !is_key::<E>(*column));
    let only_set = fields().any(|column| row.get(column).is_set());
    let mut changed = found.clone().into_active_model();
    for column in fields() {
        let value = match row.get(column) {
            ActiveValue::Set(value) => value,
            ActiveValue::Unchanged(value) if !only_set => value,
            _ => continue,
        };
        if found.get(column) != value {
            // `set` panics on a value of another type.
            changed.try_set(column, value)?;
        }
    }
    Ok(changed)
}

/// The rows of one insert, and the columns that each of them sets.
type Batch<E> = (
    Vec<<E as EntityTrait>::ActiveModel>,
    Vec<<E as EntityTrait>::Column>,
);

/// Collects the rows of one insert. Fails when they do not all set the same columns, or set none.
fn batch<E, R>(rows: impl IntoIterator<Item = R>) -> Result<Batch<E>, DbErr>
where
    E: EntityTrait,
    R: IntoActiveModel<E::ActiveModel>,
{
    let rows: Vec<E::ActiveModel> = rows
        .into_iter()
        .map(IntoActiveModel::into_active_model)
        .collect();
    let Some(first) = rows.first() else {
        return Ok((rows, Vec::new()));
    };
    let set: Vec<E::Column> = E::Column::iter()
        .filter(|column| !matches!(first.get(*column), ActiveValue::NotSet))
        .collect();
    let same = rows.iter().all(|row| {
        E::Column::iter()
            .filter(|column| !matches!(row.get(*column), ActiveValue::NotSet))
            .map(|column| column.as_str())
            .eq(set.iter().map(|column| column.as_str()))
    });
    if set.is_empty() || !same {
        return Err(DbErr::Custom(
            "the rows of one insert must set the same columns".to_owned(),
        ));
    }
    Ok((rows, set))
}

impl<Target, E, O, C, S> Repository<Target, O, C, S>
where
    Target: EntityTarget<Entity = E>,
    E: EntityTrait,
    O: 'static,
    C: ConnectionTrait,
    S: RowScope<E>,
{
    /// Inserts or updates one row and returns it (`save`). A row whose key is not complete is inserted. Otherwise the
    /// row of that key is looked up: without one the row is inserted, with one only the fields that differ are written,
    /// and nothing is sent when none does.
    ///
    /// It takes a model, an active model or a DTO. Of an active model with a field that is `Set`, only the `Set` fields
    /// are written. A model has no such mark, so all its fields are compared.
    ///
    /// Two calls for the same new key at the same time can both find no row; the second one then fails with a violation
    /// of the unique key. Use [`upsert`](Self::upsert) when that can happen. Fails when the database does.
    pub async fn save(&self, row: impl IntoActiveModel<E::ActiveModel>) -> Result<E::Model>
    where
        E::Model: IntoActiveModel<E::ActiveModel>,
        E::ActiveModel: Send,
    {
        let row = row.into_active_model();
        let db = self.checked();
        let Some(same_key) = same_key::<E>(&row) else {
            return Ok(row.insert(&db).await?);
        };
        let Some(found) = E::find().filter(same_key).one(&db).await? else {
            return Ok(row.insert(&db).await?);
        };
        let changed = changes::<E>(&found, &row)?;
        if changed.is_changed() {
            Ok(changed.update(&db).await?)
        } else {
            Ok(found)
        }
    }

    /// Writes `changes` to the row with this primary key and returns the row (`update(id, dto)`). Takes an active
    /// model, a model, or a DTO with `#[derive(DeriveIntoActiveModel)]`, where `None` leaves the column as it is.
    ///
    /// Only the `Set` fields are written; without any, all fields count, as with a model. When every field is `NotSet`,
    /// it sends no `UPDATE`, runs no hook and returns the row as it is. A key inside `changes` is ignored. The hooks of
    /// `ActiveModelBehavior` run as in [`update`](Self::update).
    ///
    /// Writes do not look at the mark of [`SoftDelete`](crate::SoftDelete): this changes deleted rows too.
    ///
    /// Fails with `DbErr::RecordNotFound` without such a row, which
    /// [`OrmExceptionFilter`](crate::OrmExceptionFilter) answers with 404, and when the database does.
    ///
    /// ```no_run
    /// # use pravel_orm::{Repository, prelude::*};
    /// # mod user { use pravel_orm::prelude::*;
    /// #   #[derive(Clone, Debug, PartialEq, DeriveEntityModel)] #[sea_orm(table_name = "users")]
    /// #   pub struct Model { #[sea_orm(primary_key)] pub id: i64, pub name: String }
    /// #   #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)] pub enum Relation {}
    /// #   impl ActiveModelBehavior for ActiveModel {} }
    /// # struct Main;
    /// # #[derive(DeriveIntoActiveModel)] #[sea_orm(active_model = "user::ActiveModel")]
    /// # struct UpdateUser { name: Option<String> }
    /// # async fn run(users: Repository<user::Entity, Main>, dto: UpdateUser) -> pravel::Result<()> {
    /// let user: user::Model = users.update_by_id(1, dto).await?;
    /// # Ok(()) }
    /// ```
    pub async fn update_by_id(
        &self,
        id: impl Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
        changes: impl IntoActiveModel<E::ActiveModel>,
    ) -> Result<E::Model>
    where
        E::Model: IntoActiveModel<E::ActiveModel>,
        E::ActiveModel: Send,
    {
        let id = id.into();
        let mut row = changes.into_active_model();
        let fields = || E::Column::iter().filter(|column| !is_key::<E>(*column));
        if !fields().any(|column| row.get(column).is_set()) {
            fields().for_each(|column| row.reset(column));
        }
        if !fields().any(|column| row.get(column).is_set()) {
            let found = E::find_by_id(id).one(&self.checked()).await?;
            return Ok(found.ok_or_else(no_row::<E>)?);
        }
        for (key, value) in E::PrimaryKey::iter().zip(id.into_value_tuple()) {
            row.try_set(key.into_column(), value)?;
        }
        match row.update(&self.checked()).await {
            Err(DbErr::RecordNotUpdated) => Err(no_row::<E>().into()),
            updated => Ok(updated?),
        }
    }

    /// Inserts rows with one statement and returns how many (`insert([..])`). No rows send nothing. Every row must set
    /// the same columns, or it fails before anything is sent: SeaORM would write `NULL` for the missing ones, not the
    /// default of the column. The hooks of `ActiveModelBehavior` do not run.
    ///
    /// A statement takes a limited number of values (rows times columns): 65535 on PostgreSQL and MySQL, 32766 on
    /// SQLite by default. Above it, the call fails; split the rows with `chunks`, in a transaction.
    pub async fn insert_many<R>(&self, rows: impl IntoIterator<Item = R>) -> Result<u64>
    where
        R: IntoActiveModel<E::ActiveModel>,
    {
        let (rows, _) = batch::<E, R>(rows)?;
        if rows.is_empty() {
            return Ok(0);
        }
        Ok(E::insert_many(rows)
            .exec_without_returning(&self.checked())
            .await?)
    }

    /// Inserts rows, and updates those that are there already (`upsert`). `conflict` names the columns of a unique
    /// index or of the key. A row that exists gets the columns that `rows` set, except `conflict` and the primary key;
    /// when nothing is left, it stays as it is. Requirements and limits are those of
    /// [`insert_many`](Self::insert_many), and `conflict` must not be empty.
    ///
    /// MySQL does not look at `conflict`: there a row exists when any of its unique keys does. On PostgreSQL, two rows
    /// with the same key in one call are an error.
    pub async fn upsert<R>(
        &self,
        rows: impl IntoIterator<Item = R>,
        conflict: impl IntoIterator<Item = E::Column>,
    ) -> Result<()>
    where
        R: IntoActiveModel<E::ActiveModel>,
    {
        let conflict: Vec<E::Column> = conflict.into_iter().collect();
        if conflict.is_empty() {
            return Err(
                DbErr::Custom("upsert needs the columns of a unique key".to_owned()).into(),
            );
        }
        let (rows, set) = batch::<E, R>(rows)?;
        if rows.is_empty() {
            return Ok(());
        }
        let rest: Vec<E::Column> = set
            .into_iter()
            .filter(|column| {
                !is_key::<E>(*column)
                    && conflict
                        .iter()
                        .all(|other| other.as_str() != column.as_str())
            })
            .collect();
        let insert = E::insert_many(rows);
        if rest.is_empty() {
            insert
                .on_conflict_do_nothing_on(conflict)
                .exec_without_returning(&self.checked())
                .await?;
        } else {
            insert
                .on_conflict(
                    OnConflict::columns(conflict)
                        .update_columns(rest)
                        .to_owned(),
                )
                .exec_without_returning(&self.checked())
                .await?;
        }
        Ok(())
    }

    /// Writes the fields of `changes` that are `Set` to every row that matches, and returns how many rows matched
    /// (`update(criteria, partial)`). Without such a field it sends nothing and returns 0. The hooks of
    /// `ActiveModelBehavior` do not run. `Condition::all()` changes every row (`updateAll`). Fails when the database
    /// does.
    pub async fn update_by(
        &self,
        filter: impl IntoCondition,
        changes: E::ActiveModel,
    ) -> Result<u64> {
        let updated = E::update_many()
            .set(changes)
            .filter(filter)
            .exec(&self.checked())
            .await?;
        Ok(updated.rows_affected)
    }

    /// Adds `value` to `column` in every row that matches, in one statement, and returns how many rows matched
    /// (`increment`). `NULL` stays `NULL`. The hooks of `ActiveModelBehavior` do not run. Fails when the database does.
    pub async fn increment(
        &self,
        filter: impl IntoCondition,
        column: E::Column,
        value: impl Into<Value>,
    ) -> Result<u64> {
        let value: Value = value.into();
        self.write_column(filter, column, Expr::col(column).add(value))
            .await
    }

    /// Subtracts `value` from `column` in every row that matches, in one statement, and returns how many rows matched
    /// (`decrement`). To stay above zero, ask for it in the filter and look at the number: 0 means that not enough was
    /// left. Two calls at the same time cannot both take the last one. Otherwise as [`increment`](Self::increment).
    pub async fn decrement(
        &self,
        filter: impl IntoCondition,
        column: E::Column,
        value: impl Into<Value>,
    ) -> Result<u64> {
        let value: Value = value.into();
        self.write_column(filter, column, Expr::col(column).sub(value))
            .await
    }

    /// Writes `expression` to `column` in every row that matches, and returns how many rows matched. Fails when the
    /// database does.
    pub(crate) async fn write_column(
        &self,
        filter: impl IntoCondition,
        column: E::Column,
        expression: SimpleExpr,
    ) -> Result<u64> {
        let updated = E::update_many()
            .col_expr(column, expression)
            .filter(filter)
            .exec(&self.checked())
            .await?;
        Ok(updated.rows_affected)
    }
}
