//! Which rows a query reads and in which order.

use sea_orm::{
    EntityTrait, Order, QueryFilter, QueryOrder, QuerySelect, Select, sea_query::IntoCondition,
};

/// Which rows to read and in which order (`FindManyOptions`). Give it to
/// [`Repository::find_with`](crate::Repository::find_with) and the methods next to it. A column of another entity does
/// not compile in `order_by`.
#[must_use]
pub struct FindOptions<E: EntityTrait> {
    /// The query with its conditions and orders.
    select: Select<E>,
    /// How many rows to leave out.
    skip: Option<u64>,
    /// How many rows to return at most.
    take: Option<u64>,
}

impl<E: EntityTrait> FindOptions<E> {
    /// Starts with every row, in no order (`{}`).
    pub fn new() -> Self {
        Self {
            select: E::find(),
            skip: None,
            take: None,
        }
    }

    /// Keeps the rows that match (`where`). A second call narrows the first one: both must hold.
    pub fn filter(mut self, filter: impl IntoCondition) -> Self {
        self.select = self.select.filter(filter);
        self
    }

    /// Sorts by `column` (`order: { column: 'ASC' }`). Further calls sort the rows that are equal so far.
    pub fn order_by(mut self, column: E::Column, order: Order) -> Self {
        self.select = self.select.order_by(column, order);
        self
    }

    /// Sorts by `column`, the smallest first (`order: { column: 'ASC' }`). The same as `order_by` with `Order::Asc`.
    pub fn order_by_asc(self, column: E::Column) -> Self {
        self.order_by(column, Order::Asc)
    }

    /// Sorts by `column`, the largest first (`order: { column: 'DESC' }`). The same as `order_by` with `Order::Desc`.
    pub fn order_by_desc(self, column: E::Column) -> Self {
        self.order_by(column, Order::Desc)
    }

    /// Leaves out the first `rows` rows (`skip`). Without an order, the database decides which rows those are.
    pub fn skip(mut self, rows: u64) -> Self {
        self.skip = Some(rows);
        self
    }

    /// Returns at most `rows` rows (`take`). `0` returns none.
    pub fn take(mut self, rows: u64) -> Self {
        self.take = Some(rows);
        self
    }

    /// Returns the query without `skip` and `take`, for the count.
    pub(crate) fn matching(&self) -> Select<E> {
        self.select.clone()
    }

    /// Returns the whole query. With `skip` and no `take` it adds the largest limit, because SQLite and MySQL have
    /// no `OFFSET` without `LIMIT`.
    pub(crate) fn into_select(self) -> Select<E> {
        let take = self
            .take
            .or_else(|| self.skip.map(|_| i64::MAX.unsigned_abs()));
        self.select.offset(self.skip).limit(take)
    }
}

impl<E: EntityTrait> Default for FindOptions<E> {
    /// The same as [`FindOptions::new`].
    fn default() -> Self {
        Self::new()
    }
}
