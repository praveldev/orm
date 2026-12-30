//! The methods of [`Repository`] that compute one value over many rows.

use pravel::Result;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QuerySelect, TryGetable,
    sea_query::{Expr, ExprTrait, IntoCondition, SimpleExpr},
};

use crate::{EntityTarget, Repository, RowScope};

/// Keeps [`Summable`] to the types of this module.
mod sealed {
    /// Implemented for the types that [`Summable`](super::Summable) is implemented for.
    pub trait Sealed {}

    impl Sealed for i64 {}
    impl Sealed for f64 {}
}

/// A result of [`Repository::sum`]: `i64` or `f64`, as the number that `sum` of TypeORM returns. Sealed.
pub trait Summable: TryGetable + sealed::Sealed {
    /// Returns the name of the SQL type of the sum on `backend`. Corresponds to nothing in NestJS.
    #[doc(hidden)]
    fn sql_type(backend: DbBackend) -> &'static str;
}

impl Summable for i64 {
    /// Returns the type of 64-bit integers in a `CAST`.
    fn sql_type(backend: DbBackend) -> &'static str {
        match backend {
            DbBackend::MySql => "SIGNED",
            _ => "BIGINT",
        }
    }
}

impl Summable for f64 {
    /// Returns the type of 64-bit floating-point numbers in a `CAST`.
    fn sql_type(backend: DbBackend) -> &'static str {
        match backend {
            DbBackend::MySql => "DOUBLE",
            _ => "DOUBLE PRECISION",
        }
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
    /// Adds up `column` over the rows that match (`sum`), or returns `None` when there is no value to add. Choose `i64`
    /// for a column of whole numbers, which is exact, and `f64` otherwise: `i64` drops or rounds the fraction. Fails
    /// when the sum does not fit, except on MySQL, which returns the nearest `i64`.
    pub async fn sum<T: Summable>(
        &self,
        column: E::Column,
        filter: impl IntoCondition,
    ) -> Result<Option<T>> {
        let backend = self.connection().get_database_backend();
        let sum = Expr::col(column.as_column_ref())
            .sum()
            .cast_as(T::sql_type(backend));
        self.aggregate(sum, filter).await
    }

    /// Returns the average of `column` over the rows that match (`average`), or `None` when there is no value. Fails
    /// when the database does.
    pub async fn average(
        &self,
        column: E::Column,
        filter: impl IntoCondition,
    ) -> Result<Option<f64>> {
        let backend = self.connection().get_database_backend();
        let average = Expr::col(column.as_column_ref())
            .avg()
            .cast_as(<f64 as Summable>::sql_type(backend));
        self.aggregate(average, filter).await
    }

    /// Returns the smallest value of `column` among the rows that match (`minimum`), or `None` when there is no value.
    /// `T` is the type of the column in the model. Fails when it is another one.
    pub async fn minimum<T: TryGetable>(
        &self,
        column: E::Column,
        filter: impl IntoCondition,
    ) -> Result<Option<T>> {
        self.aggregate(Expr::col(column.as_column_ref()).min(), filter)
            .await
    }

    /// Returns the largest value of `column` among the rows that match (`maximum`), or `None` when there is no value.
    /// Otherwise as [`minimum`](Self::minimum).
    pub async fn maximum<T: TryGetable>(
        &self,
        column: E::Column,
        filter: impl IntoCondition,
    ) -> Result<Option<T>> {
        self.aggregate(Expr::col(column.as_column_ref()).max(), filter)
            .await
    }

    /// Reads the one value that `expression` has over the rows that match. Fails when the database does, or when the
    /// value does not fit `T`.
    async fn aggregate<T: TryGetable>(
        &self,
        expression: SimpleExpr,
        filter: impl IntoCondition,
    ) -> Result<Option<T>> {
        let value = S::scope(E::find())
            .select_only()
            .expr_as(expression, "value")
            .filter(filter)
            .into_tuple::<Option<T>>()
            .one(&self.checked())
            .await?;
        Ok(value.flatten())
    }
}
