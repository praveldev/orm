//! A transaction tied to the database it began on.

use std::marker::PhantomData;

use pravel::Result;
use sea_orm::DatabaseTransaction;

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

    /// Returns the transaction of SeaORM, for its queries: `User::find().all(tx.connection())` (`queryRunner.manager`).
    pub fn connection(&self) -> &DatabaseTransaction {
        &self.inner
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
