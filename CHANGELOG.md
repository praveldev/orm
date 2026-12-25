# Changelog

`pravel-orm` follows [Semantic Versioning](https://semver.org). Before 1.0, a new minor version may break code, and its entry says what to write instead.

## Unreleased

- `FindOptions` (filters, order, `skip`, `take`) with `Repository::find_with`, `find_one_with`, `find_and_count`, `find_as` and `find_one_as`.
- More methods of `Repository`: `find_one_by_or_fail`, `find_one_by_id_or_fail` and `exists_by`; `save`, `insert_many`, `upsert`, `update_by`, `increment` and `decrement`; `sum`, `average`, `minimum` and `maximum`, with the sealed trait `Summable`; and, inside a transaction, `find_one_by_with_lock` with `LockMode`.
- `Transaction::repository` returns the repository of an entity in the transaction.
- `Condition` of SeaORM is in the prelude.
- Every method of `Repository` that takes a value returns an error, `DbErr::TryIntoErr`, instead of panicking when it gets a `u64` above `i64::MAX` on SQLite or PostgreSQL, also with `with_transaction`. A lookup of such a key, as in `find_one_by_id`, is the error and not `None`. Queries that you run on `connection()` with SeaORM are not covered and still panic.
- Plain SQL on `Database` and `Transaction`: `query` and `query_one` fill a struct by the names of the columns, `query_tuples` and `query_one_tuple` read columns by position, and `execute` returns the number of changed rows. The text has the placeholders of the database. Text made at run time needs `sqlx::AssertSqlSafe`. `FromQueryResult` is in the prelude. A parameter that the database cannot take, such as a `u64` above `i64::MAX` on SQLite and PostgreSQL or an array on SQLite, is an error and not the panic of SeaORM.
- An application no longer needs `sea-orm` in its manifest: `use pravel_orm::prelude::*;` is enough for the file of an entity.
- New cargo features of `pravel-orm`: `with-chrono`, `with-time`, `with-uuid`, `with-json`, `with-rust_decimal`, `with-bigdecimal` and `mock`. None is on by default. The `macros` of SeaORM are now always on.
- An application that declares `sea-orm` 2.x needs no change. If you remove `sea-orm = "2"` from your manifest, you also lose its default features, among them `with-chrono`, `with-uuid` and `with-json`: name the ones you need on `pravel-orm`. Types of columns implement serde only with `with-json` too. `stream` is not forwarded: to call `.stream(..)`, keep `sea-orm` in your manifest.

## 0.1.0

- The first version, for [pravel](https://github.com/praveldev/pravel) 0.1.0.
