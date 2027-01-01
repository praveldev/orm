//! A transaction tied to the database it began on.

use std::marker::PhantomData;

use pravel::Result;
use sea_orm::{DatabaseExecutor, DatabaseTransaction, FromQueryResult, TryGetableMany, Value};
use sqlx::SqlSafeStr;

use crate::{EntityTarget, Repository, sql};

/// A transaction on the database of `O` (a `QueryRunner` that has begun a transaction). Dropping it without
/// [`Transaction::commit`] rolls it back.
pub struct Transaction<O> {
    inner: DatabaseTransaction,
    marker: PhantomData<fn() -> O>,
}

impl<O> Transaction<O> {
    /// Wraps a transaction that has begun.
    pub(crate) fn new(inner: DatabaseTransaction) -> Self {
        Self {
            inner,
            marker: PhantomData,
        }
    }

    /// Returns the transaction of SeaORM, for its queries: `User::find_all().all(tx.connection())` (`queryRunner.manager`).
    /// Their values are not checked: on SQLite and PostgreSQL, a `u64` above `i64::MAX` makes them panic.
    pub fn connection(&self) -> &DatabaseTransaction {
        &self.inner
    }

    /// Returns the repository of `Target` in this transaction (`manager.getRepository`), for code that has no repository
    /// to pass to [`Repository::with_transaction`].
    pub fn repository<Target: EntityTarget>(&self) -> Repository<Target, O, DatabaseExecutor<'_>> {
        Repository::new(DatabaseExecutor::Transaction(&self.inner))
    }

    /// Runs plain SQL in this transaction and returns every row as a `T`, filled by the names of the columns
    /// (`queryRunner.query`). Text, parameters and errors are those of [`Database::query`](crate::Database::query).
    pub async fn query<T: FromQueryResult>(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<Vec<T>> {
        sql::query(&self.inner, sql, parameters).await
    }

    /// Like [`query`](Self::query), in this transaction, for the first row, or `None` without one (`queryRunner.query`).
    /// Further rows are not an error; add `LIMIT 1` and `ORDER BY` when there can be some. Fails as `query` does.
    pub async fn query_one<T: FromQueryResult>(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<Option<T>> {
        sql::query_one(&self.inner, sql, parameters).await
    }

    /// Like [`query`](Self::query), in this transaction, with the columns by position (`queryRunner.query`):
    /// `(String, i64)`, or `i64` for a single column. Up to 12 columns; those after the last one of `T` are ignored. Fails as
    /// `query` does, and when the row has fewer columns than `T`.
    pub async fn query_tuples<T: TryGetableMany>(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<Vec<T>> {
        sql::query_tuples(&self.inner, sql, parameters).await
    }

    /// Like [`query_tuples`](Self::query_tuples), in this transaction, for the first row, or `None` without one
    /// (`queryRunner.query`). Fails as `query_tuples` does.
    pub async fn query_one_tuple<T: TryGetableMany>(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<Option<T>> {
        sql::query_one_tuple(&self.inner, sql, parameters).await
    }

    /// Runs one statement that returns no rows in this transaction, and returns how many rows it inserted, updated or
    /// deleted (`queryRunner.query`). The number says nothing for other statements, such as `CREATE TABLE`. Text and
    /// parameters are those of [`query`](Self::query). Fails when the database does.
    pub async fn execute(
        &self,
        sql: impl SqlSafeStr,
        parameters: impl IntoIterator<Item = Value>,
    ) -> Result<u64> {
        sql::execute(&self.inner, sql, parameters).await
    }

    /// Keeps the changes (`commitTransaction`). Fails when the database refuses, and then nothing is kept.
    pub async fn commit(self) -> Result<()> {
        Ok(self.inner.commit().await?)
    }

    /// Discards the changes now (`rollbackTransaction`). Dropping does the same later. Fails when the connection is
    /// lost.
    pub async fn rollback(self) -> Result<()> {
        Ok(self.inner.rollback().await?)
    }
}
