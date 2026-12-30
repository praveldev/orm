---
name: pravel-orm
description: "Databases for pravel (Rust) on SeaORM, the counterpart of @nestjs/typeorm. Use for PostgreSQL, MySQL or SQLite, TypeOrmModule, entities, InjectRepository, CRUD, transactions, soft delete, upsert, raw SQL queries, migrations, or database errors."
---

# pravel-orm

## Install

This is for the next version: the published 0.1.0 does not have the prelude or these features, and there the application also declares `sea-orm = { version = "2", features = ["macros"] }` and imports from `sea_orm`.

No database is on by default. Do not add `sea-orm`: the derives of an entity need the name `sea_orm` in scope, which `use pravel_orm::prelude::*;` brings (in each `mod` that derives one); for a SeaORM feature that is not forwarded, declaring `sea-orm` 2.x yourself still works.

```toml
pravel-orm = { version = "0.1.0", features = ["postgres", "tls"] }
```

Or `pravel add pravel-orm -F postgres,tls`. Testing also needs `pravel-testing`.

| Feature | Adds |
|---|---|
| `postgres`, `mysql`, `sqlite` | the driver (choose at least one) |
| `tls` | encrypted connections |
| `with-chrono`, `with-time`, `with-uuid`, `with-json`, `with-rust_decimal`, `with-bigdecimal` | column types of SeaORM; for serde on them, `with-json` too |
| `mock` | `MockDatabase`, for tests |
| `migrations`, `synchronize` | ways to create tables, see below |

## Minimal example

It needs the features `sqlite` and `synchronize`.

```rust
use pravel::prelude::*;
use pravel_orm::{Database, OrmExceptionFilter, OrmModule, OrmOptions, Repository};
use pravel_orm::prelude::*;
use user::Entity as User;

/// The table of users.
mod user {
    use pravel_orm::prelude::*;

    /// One user.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "users")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
    }

    /// No relations.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Names the database.
pub struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// A real application takes the URL from its settings, and runs migrations in place of `synchronize`.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(OrmOptions::new("sqlite::memory:").synchronize(|schema| schema.register(User)))
    }
}

/// Keeps the users.
#[injectable]
impl UsersService {
    /// Takes the repository and the database.
    fn constructor(users: Repository<User, MainDb>, db: Database<MainDb>);

    /// Stores a user in a transaction.
    pub async fn register(name: String) -> Result<user::Model> {
        self.db
            .transaction(async |tx| {
                let row = user::ActiveModel { name: Set(name), ..Default::default() };
                self.users.with_transaction(tx).insert(row).await
            })
            .await
    }
}

/// The application.
#[module(
    imports = [OrmModule<MainDb>],
    providers = [
        UsersService,
        Repository<User, MainDb>,
        { provide: APP_FILTER, use_class: OrmExceptionFilter },
    ],
    exports = [UsersService],
)]
pub struct AppModule;

/// Stores a user.
#[pravel::main]
async fn main() -> Result<(), AppError> {
    let mut app = Factory::create_application_context::<AppModule>().await?;
    let ada = app.get::<UsersService>().register("Ada".to_owned()).await.expect("the database works");
    assert_eq!(ada.name, "Ada");
    app.close().await
}
```

## Common tasks

**You must use the functions. Plain SQL is the last resort.** Take the first that can do the work:

1. A method of the repository.
2. A query of SeaORM on `repository.connection()`: joins, groups, subqueries.
3. [Plain SQL](#plain-sql), only when 1 and 2 cannot express it (a recursive query, a window function, a feature of one database), with a comment that says why. Never for `INSERT`, `UPDATE`, `DELETE`, `ON CONFLICT`, sums, joins, `EXISTS` or `CREATE TABLE`.

Methods of `Repository` (0.1.0 has only the plain finds, counts, `insert`, `update`, `delete_by_id` and `delete_by`):

- Read: `find()`, `find_by(filter)`, `find_one_by(filter)`, `find_one_by_id(id)`, `find_one_by_or_fail(filter)`, `find_one_by_id_or_fail(id)`, `exists_by(filter)`, `count()`, `count_by(filter)`.
- With `FindOptions::new().filter(..).order_by_desc(column).skip(n).take(n)`: `find_with`, `find_one_with`, `find_and_count`, and `find_as::<T>` for some columns.
- Numbers: `sum::<i64>(column, filter)`, `average`, `minimum`, `maximum`.
- Write: `insert(row)`, `insert_many(rows)`, `save(row)`, `upsert(rows, [Column::Name])`, `update(active_model)`, `update_by(filter, changes)`, `increment(filter, column, n)`, `decrement(filter, column, n)`, `delete_by_id(id)` (gives `bool`), `delete_by(filter)` (gives a count).
- In a transaction: `find_one_by_with_lock(filter, LockMode::..)`.

Soft delete: a column `pub deleted_at: Option<ChronoDateTimeUtc>` (feature `with-chrono`), `impl SoftDelete for Entity { const DELETED_AT: Column = Column::DeletedAt; }`, and `SoftDeleteRepository<User, MainDb>` in place of `Repository<User, MainDb>` in `providers` and `constructor`. It adds `soft_delete_by_id`, `soft_delete_by`, `restore_by_id`, `restore_by` and `with_deleted()`. It hides deleted rows from its reads only: a plain `Repository`, queries of SeaORM (start them with `User::find_not_deleted()`) and plain SQL show them, writes change them, and `delete_by_id` removes for good.

| Task | Code |
|---|---|
| Filter | `find_by(user::Column::Name.eq("Ada"))` (`ColumnTrait` is in the prelude) |
| 404 when absent | `find_one_by_id_or_fail(id).await?`, with `OrmExceptionFilter` |
| Update | `let mut m = model.into_active_model(); m.name = Set(name); users.update(m).await?` (both names are in the prelude) |
| Join with a group | `User::find().select_only().column(..).column_as(note::Column::Id.count(), "notes").left_join(Note).group_by(user::Column::Id).into_model::<Author>().all(users.connection())` |
| `EXISTS` | `count_by(user::Column::Id.in_subquery(..))` with a `QueryTrait::into_query` of the other entity |
| Any other query | SeaORM: `User::find()...all(users.connection())`; other traits from `pravel_orm::sea_orm`, as `QueryOrder` |
| Manual transaction | `let tx = db.begin().await?; ... tx.commit().await?;`; `begin_with(options)` for isolation |
| Raw sqlx pool | `db.postgres_pool()?`, `mysql_pool()?`, `sqlite_pool()?` |
| Health check | `db.ping()` |

`OrmOptions::new(url)` with `postgres://`, `mysql://` or `sqlite:`. Methods: `max_connections` (10; 1 for SQLite), `acquire_timeout` (5 s), `retry_attempts` (10), `retry_delay` (3 s), `logging(true)`, `migrations_run(..)`, `connect_options(..)`.

Tables (`migrations` and `synchronize` are not in 0.1.0; they come with the next release):

- Feature `migrations`: `OrmOptions::migrations::<Migrator>()` runs what is pending at the start. Write a migration with `use pravel_orm::migrations::*;` (the prelude of `sea-orm-migration`), one file each: its name is the name of the file. `db.run_migrations::<Migrator>()` and `db.undo_last_migration::<Migrator>()` run them by hand.
- Feature `synchronize`: `OrmOptions::synchronize(|schema| schema.register(User).register(Order))` creates what the tables of the listed entities lack. Development and tests only. It never drops or changes a column.

## Plain SQL

Not in 0.1.0; it comes with the next release. **The last resort:** see the order in [Common tasks](#common-tasks). The example below shows only the calls; for these statements an application uses the repository.

```ts
const cats = await dataSource.query('SELECT id, name FROM cats WHERE id > ?', [3]);
```

```rust
use pravel_orm::prelude::*;
use pravel_orm::{Database, OrmOptions};

/// Names the database.
struct MainDb;

/// One row, filled by the names of the columns.
#[derive(FromQueryResult)]
struct CatName {
    id: i64,
    name: String,
}

/// Creates a table and runs each kind of statement. Fails when the database does.
#[pravel::main]
async fn main() -> pravel::Result<()> {
    let db = Database::<MainDb>::connect(&OrmOptions::new("sqlite::memory:")).await?;
    db.execute("CREATE TABLE cats (id INTEGER PRIMARY KEY, name TEXT NOT NULL)", []).await?;
    db.transaction(async |tx| tx.execute("INSERT INTO cats (name) VALUES (?)", ["Tom".into()]).await)
        .await?;
    let cats: Vec<CatName> = db.query("SELECT id, name FROM cats WHERE id > ?", [0.into()]).await?;
    assert!(cats.iter().all(|cat| cat.id == 1 && cat.name == "Tom"));
    let total: Option<i64> = db.query_one_tuple("SELECT count(*) FROM cats", []).await?;
    assert_eq!(total, Some(1));
    Ok(())
}
```

- On `Database` and `Transaction`: `query`, `query_one` (by name); `query_tuples`, `query_one_tuple` (by position, for one to three columns, 12 at most); `execute` (changed rows). By name into a struct is the normal form.
- Values go in the parameters, `[]` without any. `?` for SQLite and MySQL, `$1` for PostgreSQL; not translated.
- Text made at run time needs `pravel_orm::sqlx::AssertSqlSafe(text)`; never with user input in it.
- A misspelt column gives `None` for an `Option` field. SQLite reads a missing parameter as `NULL`.
- A count is an `i64`. A `u64` above `i64::MAX` is an error on SQLite and PostgreSQL, in plain SQL and in the methods of a repository; SeaORM on `connection()` panics on it, so check it first.
- `query_one` and `query_one_tuple` add no `LIMIT`.
- Inside `transaction` call `tx.query`, not `db.query`.
- A function used inside and outside a transaction takes `&Transaction<MainDb>`; a caller without one begins one (current recommendation).

## Rules that are easy to get wrong

- On another machine use TLS that verifies the server: `?sslmode=verify-full` (PostgreSQL), `ssl-mode=verify_identity` (MySQL), with the feature `tls`.
- Register `OrmExceptionFilter`. Without it database errors are logged with `Debug`, which can contain row values. With it: unique or foreign key violation 409, missing row 404, no connection 503, else 500.
- Inside `transaction`, use `repo.with_transaction(tx)` for every query. A plain repository uses another connection: not rolled back, and with one connection (SQLite) it waits and fails. The compiler does not catch this.
- `transaction` commits on `Ok`, rolls back on `Err`; a dropped transaction rolls back.
- `update` takes an active model; only `Set` fields are written.
- Each module lists its `Repository<Entity, Marker>` in `providers` and imports `OrmModule<Marker>`.
- `Value` is in both `pravel::prelude` and `pravel_orm::prelude`: a file that imports both and uses the name also needs `use pravel::Value;` or `use pravel_orm::sea_orm::Value;`.
- One marker per database. Percent-encode `/`, `#`, `@` in passwords.
- Never use `synchronize` for a database whose rows matter: write a migration. Nodes that start together wait for one another in `migrations` on PostgreSQL only; on MySQL migrate from the deployment. `migrations_run` takes no lock of its own.
- The crate has never been run against MySQL.

## Testing

Use SQLite in memory (feature `sqlite`), or replace the database with `pravel-testing`; then nothing connects:

```text
let db = Database::<MainDb>::connect(&OrmOptions::new("sqlite::memory:")).await?;
let module = Test::create_testing_module::<AppModule>()
    .override_provider::<Database<MainDb>>()
    .use_value(Arc::new(db))
    .compile()
    .await?;
```

Create the tables first. `Database::from_connection(conn)` also accepts a SeaORM `MockDatabase` connection (feature `mock`, `use pravel_orm::sea_orm::{DbBackend, MockDatabase};`).

## Do not

| NestJS habit | Write instead |
|---|---|
| `TypeOrmModule.forFeature([User])`, `@InjectRepository` | `Repository<User, MainDb>` in `providers` and `constructor` |
| `dataSource.query('INSERT ..')`, `UPDATE`, `ON CONFLICT` as text | `insert`, `update_by`, `upsert` |
| `softDelete` on a normal repository | `SoftDeleteRepository` |
| `findOneBy({ id })` | `find_one_by_id(id)` |
| `synchronize: true` in production | `migrations::<Migrator>()` |
| `autoLoadEntities` | list each entity in `synchronize(..)` |
| `manager.withRepository` forgotten in a transaction | `with_transaction(tx)` |

Not supported: `autoLoadEntities`, entity subscribers, non-SQL stores.
