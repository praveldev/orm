![Pravel ORM: PostgreSQL, MySQL and SQLite through SeaORM](https://raw.githubusercontent.com/praveldev/orm/main/assets/banner.png)

# Pravel ORM

[![CI](https://github.com/praveldev/orm/actions/workflows/ci.yml/badge.svg)](https://github.com/praveldev/orm/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Rust 1.100+](https://img.shields.io/badge/rust-1.100%2B-orange.svg)](Cargo.toml)

> **Status: in development and not ready for production.** `pravel-orm` is an extension of [Pravel](https://github.com/praveldev/pravel), a Rust framework with the structure of NestJS. Its API may change before 1.0.

`pravel-orm` is the counterpart of `@nestjs/typeorm`, on [SeaORM](https://www.sea-ql.org/SeaORM/). Every Rust block on this page is a doctest, on SQLite in memory. The crate is also tested with PostgreSQL 17. **It has never been run against MySQL.**

```toml
pravel-orm = { version = "0.1.0", features = ["postgres", "tls", "migrations"] }
```

This is for the next version: the published 0.1.0 does not have the prelude or these features, and there the application also declares `sea-orm = { version = "2", features = ["macros"] }` and imports from `sea_orm`.

No database is on by default: choose `postgres`, `mysql` or `sqlite`, and `tls` for encrypted connections. The other features are those of SeaORM for column types, `with-chrono`, `with-time`, `with-uuid`, `with-json`, `with-rust_decimal` and `with-bigdecimal`, and `mock` for `MockDatabase` in tests; none is on by default. A column type implements serde only with `with-json` too. **For a database on another machine, write `?sslmode=verify-full`** in the URL of PostgreSQL (`ssl-mode=verify_identity` for MySQL): without it the driver may connect without checking who answers.

**Inside `transaction`, each repository needs `with_transaction(tx)`.** One without it uses another connection: it does not see the changes, and they are not rolled back. With one connection, as in SQLite, it waits and fails. The compiler cannot see this.

**List `OrmExceptionFilter`.** Without it an error of the database is a 500, and the log has the `Debug` text of the error, which for PostgreSQL holds values of the row.

## Entities, repositories, a transaction

The application declares no `sea-orm`. The derives of an entity need the name `sea_orm` in scope, which `use pravel_orm::prelude::*;` brings (in each `mod` that derives one); for a SeaORM feature that is not forwarded, declaring `sea-orm` 2.x yourself still works. `Value` is in both `pravel::prelude` and `pravel_orm::prelude`: a file that imports both and uses the name also needs `use pravel::Value;` or `use pravel_orm::sea_orm::Value;`.

The examples of this page need the features `sqlite`, `synchronize` and `migrations`; the last one brings `with-chrono`.

NestJS:

```ts
@Module({
  imports: [TypeOrmModule.forRoot({ type: 'sqlite', database: ':memory:' }), TypeOrmModule.forFeature([User])],
  providers: [UsersService],
})
export class AppModule {}

@Injectable()
export class UsersService {
  constructor(@InjectRepository(User) private users: Repository<User>, private db: DataSource) {}
  register(name: string) {
    return this.db.transaction((manager) => manager.save(User, { name }));
  }
}
```

pravel:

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

## Reading and writing rows

**Always use the functions. Plain SQL is the last resort.** Take the first of these that can do the work:

1. **A method of the repository.** It covers nearly everything: see the table.
2. **A query of SeaORM** on `repository.connection()`, for joins, groups and subqueries. The compiler checks its tables and columns.
3. **[Plain SQL](#plain-sql)**, only when neither can express the query. Write above it why.

The reason: the compiler finds a renamed column in 1 and 2, the values are always parameters, and the same code runs on each database. Plain SQL has none of this.

**Not in 0.1.0:** it has `find`, `find_by`, `find_one_by`, `find_one_by_id`, `count`, `count_by`, `insert`, `update`, `delete_by_id` and `delete_by`. The other methods come with the next release.

| TypeORM | Method of the repository |
|---|---|
| `find()`, `findBy`, `findOneBy` | `find()`, `find_by(filter)`, `find_one_by(filter)`, `find_one_by_id(id)` |
| `find({ where, order, skip, take })`, `findOne({ .. })` | `find_with(options)`, `find_one_with(options)` with `FindOptions` |
| `findAndCount` | `find_and_count(options)` |
| `find({ select })` | `find_as::<T>(options)`, `find_one_as::<T>(options)` |
| `findOneByOrFail` | `find_one_by_or_fail(filter)`, `find_one_by_id_or_fail(id)`: 404 with `OrmExceptionFilter` |
| `existsBy`, `count`, `countBy` | `exists_by(filter)`, `count()`, `count_by(filter)` |
| `sum`, `average`, `minimum`, `maximum` | `sum::<i64>(column, filter)`, `average`, `minimum`, `maximum` |
| `insert`, `save` | `insert(row)`, `insert_many(rows)`, `save(row)` |
| `upsert` (`ON CONFLICT`) | `upsert(rows, [Column::Name])` |
| `update(id, ..)`, `update(criteria, ..)` | `update(active_model)`, `update_by(filter, changes)` |
| `increment`, `decrement` | `increment(filter, column, n)`, `decrement(filter, column, n)` |
| `delete(id)`, `delete(criteria)` | `delete_by_id(id)`, `delete_by(filter)` |
| `softDelete`, `restore`, `withDeleted` | those of [`SoftDeleteRepository`](#soft-delete) |
| `lock: { mode: 'pessimistic_write' }` | `find_one_by_with_lock(filter, LockMode::..)`, in a transaction |

This example uses no modules, and has no line of SQL:

```rust
use pravel_orm::prelude::*;
use pravel_orm::sea_orm::{QuerySelect, QueryTrait};
use pravel_orm::{Database, FindOptions, OrmOptions, Repository};
use note::Entity as Note;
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
        #[sea_orm(unique)]
        pub name: String,
        pub credit: i64,
    }

    /// The relation is written at the notes, which have the column.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl Related<super::note::Entity> for Entity {
        /// Joins the notes of a user.
        fn to() -> RelationDef {
            super::note::Relation::User.def().rev()
        }
    }

    impl ActiveModelBehavior for ActiveModel {}
}

/// The table of notes.
mod note {
    use pravel_orm::prelude::*;

    /// One note.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "notes")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub user_id: i64,
    }

    /// A note belongs to a user.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {
        #[sea_orm(belongs_to = "super::user::Entity", from = "Column::UserId", to = "super::user::Column::Id")]
        User,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

/// Names the database.
struct MainDb;

/// A user with the number of their notes.
#[derive(FromQueryResult)]
struct Author {
    name: String,
    notes: i64,
}

/// Writes and reads users with the methods of the repository, and joins with SeaORM.
#[pravel::main]
async fn main() -> pravel::Result<()> {
    let options = OrmOptions::new("sqlite::memory:")
        .synchronize(|schema| schema.register(User).register(Note));
    let db = Database::<MainDb>::connect(&options).await?;
    let users: Repository<User, MainDb> = db.repository();
    let notes: Repository<Note, MainDb> = db.repository();

    // `ON CONFLICT`: adds Ada and Eve, and then changes the credit of Ada.
    for (name, credit) in [("Ada", 1), ("Eve", 5), ("Ada", 3)] {
        let row = user::ActiveModel { name: Set(name.to_owned()), credit: Set(credit), ..Default::default() };
        users.upsert([row], [user::Column::Name]).await?;
    }
    // Takes 2 of the credit only when there is enough. 0 means that there was not.
    let enough = Condition::all().add(user::Column::Name.eq("Ada")).add(user::Column::Credit.gte(2));
    assert_eq!(users.decrement(enough, user::Column::Credit, 2_i64).await?, 1);
    assert_eq!(users.sum::<i64>(user::Column::Credit, Condition::all()).await?, Some(6));

    let page = FindOptions::new().filter(user::Column::Credit.gt(0)).order_by_desc(user::Column::Credit).take(1);
    let (first, total) = users.find_and_count(page).await?;
    assert!(total == 2 && first.iter().all(|user| user.name == "Eve"));

    // Two writes that belong together.
    db.transaction(async |tx| {
        let ada = users.with_transaction(tx).find_one_by_or_fail(user::Column::Name.eq("Ada")).await?;
        notes.with_transaction(tx).insert(note::ActiveModel { user_id: Set(ada.id), ..Default::default() }).await
    })
    .await?;

    // A join with a group is a query of SeaORM.
    let authors: Vec<Author> = User::find()
        .select_only()
        .column(user::Column::Name)
        .column_as(note::Column::Id.count(), "notes")
        .left_join(Note)
        .group_by(user::Column::Id)
        .into_model()
        .all(users.connection())
        .await?;
    assert!(authors.iter().all(|author| (author.name == "Ada") == (author.notes == 1)));

    // The users that have a note, where SQL would say `EXISTS`: a filter with a subquery.
    let writers = Note::find().select_only().column(note::Column::UserId).into_query();
    assert_eq!(users.count_by(user::Column::Id.in_subquery(writers)).await?, 1);
    Ok(())
}
```

- `update` writes only the fields that are `Set`. `update_by`, `insert_many`, `upsert`, `increment` and `decrement` do not run the hooks of `ActiveModelBehavior`.
- `save` looks for the row first. Two calls for the same new key at the same time can fail; `upsert` cannot.
- `upsert` needs a unique index on the columns that you name. MySQL ignores these columns and looks at every unique key.
- The traits for queries are not in the prelude: `use pravel_orm::sea_orm::{QueryOrder, QuerySelect};`.
- Values in the queries that you run on `connection()` are not checked: there SeaORM panics on a `u64` above `i64::MAX` on SQLite and PostgreSQL. The methods of the repository return an error.

## Soft delete

**Not in 0.1.0:** soft delete comes with the next release.

A soft delete marks a row with the time instead of removing it. The entity needs a time that can be `NULL` and one line that names the column. The time type needs the feature `with-chrono`.

NestJS:

```ts
@Entity()
export class Cat {
  @PrimaryGeneratedColumn() id: number;
  @Column() name: string;
  @DeleteDateColumn() deletedAt?: Date;
}

await cats.softDelete(1);
await cats.find({ withDeleted: true });
await cats.restore(1);
```

pravel:

```rust
use pravel_orm::prelude::*;
use pravel_orm::{Database, OrmOptions, SoftDelete, SoftDeleteRepository};
use cat::Entity as Cat;

/// The table of cats.
mod cat {
    use pravel_orm::prelude::*;

    /// One cat. `deleted_at` is `NULL` until the cat is deleted.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "cats")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        pub deleted_at: Option<ChronoDateTimeUtc>,
    }

    /// No relations.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

impl SoftDelete for Cat {
    const DELETED_AT: cat::Column = cat::Column::DeletedAt;
}

/// Names the database.
struct MainDb;

/// Deletes a cat and brings it back.
#[pravel::main]
async fn main() -> pravel::Result<()> {
    let options = OrmOptions::new("sqlite::memory:").synchronize(|schema| schema.register(Cat));
    let db = Database::<MainDb>::connect(&options).await?;
    let cats: SoftDeleteRepository<Cat, MainDb> = db.soft_delete_repository();
    let tom = cats.insert(cat::ActiveModel { name: Set("Tom".to_owned()), ..Default::default() }).await?;

    assert!(cats.soft_delete_by_id(tom.id).await?);
    assert_eq!(cats.find_one_by_id(tom.id).await?, None);
    assert_eq!(cats.with_deleted().count().await?, 1);

    assert!(cats.restore_by_id(tom.id).await?);
    assert_eq!(cats.count().await?, 1);
    Ok(())
}
```

In a module, list `SoftDeleteRepository<Cat, MainDb>` in `providers` and ask for it in `constructor`, as for a `Repository`.

| TypeORM | `SoftDeleteRepository` |
|---|---|
| `softDelete(id)`, `softDelete(criteria)` | `soft_delete_by_id(id)` (whether it did), `soft_delete_by(filter)` (how many) |
| `restore(id)`, `restore(criteria)` | `restore_by_id(id)`, `restore_by(filter)` |
| `withDeleted: true` | `with_deleted()`; add `Column::DeletedAt.is_not_null()` for the deleted ones only |
| `manager.getRepository(Cat)` | `with_transaction(tx)` or `tx.soft_delete_repository::<Cat>()` |

What to know:

- **The type decides, not the entity.** `SoftDeleteRepository` hides deleted rows from every read. A plain `Repository` of the same entity shows them, where TypeORM hides them.
- **Writes do not look at the mark:** `update`, `update_by`, `increment`, `decrement`, `upsert` and `save` change deleted rows too. `delete_by_id` and `delete_by` remove rows for good.
- **Queries of SeaORM and plain SQL see deleted rows.** Start them with `Cat::find_not_deleted()` in place of `Cat::find()`; a joined table needs the filter as well.
- A deleted row still holds its unique values: a new cat with the same unique name fails.
- Rows that refer to the deleted one stay as they are; nothing cascades.

## Plain SQL

**Not in 0.1.0:** plain SQL comes with the next release.

**This is the last resort.** Use it only when neither the repository nor a query of SeaORM can express the statement, such as a recursive query, a window function or a feature of one database. It is not for `INSERT`, `UPDATE`, `ON CONFLICT`, sums, joins or `EXISTS`: [there are functions for them](#reading-and-writing-rows). Tables come from [migrations](#creating-and-changing-tables).

`Database` and `Transaction` both have `query`, `query_one`, `query_tuples`, `query_one_tuple` and `execute`.

NestJS:

```ts
const path = await dataSource.query(
  `WITH RECURSIVE up AS (SELECT * FROM categories WHERE id = ? UNION ALL
   SELECT c.* FROM categories c JOIN up ON c.id = up.parent_id) SELECT id, name FROM up`,
  [2],
);
```

pravel. The methods need no macro. The derive `FromQueryResult` is one of SeaORM.

```rust
use pravel_orm::prelude::*;
use pravel_orm::sqlx::AssertSqlSafe;
use pravel_orm::{Database, OrmOptions, Repository};
use category::Entity as Category;

/// The table of categories, a tree.
mod category {
    use pravel_orm::prelude::*;

    /// One category. The root has no parent.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "categories")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: i64,
        pub parent_id: Option<i64>,
        pub name: String,
    }

    /// No relations.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Names the database.
struct MainDb;

/// One step of the way to the root, filled by the names of the columns.
#[derive(FromQueryResult)]
struct Step {
    id: i64,
    name: String,
}

/// Plain SQL, because the depth of the tree is not known: only a recursive query reads it at once.
const PATH: &str = "WITH RECURSIVE up AS (SELECT id, parent_id, name FROM categories WHERE id = ? UNION ALL \
     SELECT c.id, c.parent_id, c.name FROM categories c JOIN up ON c.id = up.parent_id)";

/// Stores a tree with the repository, and reads the way to its root with SQL.
#[pravel::main]
async fn main() -> pravel::Result<()> {
    let options = OrmOptions::new("sqlite::memory:").synchronize(|schema| schema.register(Category));
    let db = Database::<MainDb>::connect(&options).await?;
    let categories: Repository<Category, MainDb> = db.repository();
    let rows = [(1, None, "Animals"), (2, Some(1), "Cats")];
    let rows = rows.map(|(id, parent_id, name)| category::ActiveModel {
        id: Set(id),
        parent_id: Set(parent_id),
        name: Set(name.to_owned()),
    });
    categories.insert_many(rows).await?;

    // By name into a struct: the normal form. The text is made at run time, from constants of the application only.
    let sql = format!("{PATH} SELECT id, name FROM up ORDER BY id");
    let path: Vec<Step> = db.query(AssertSqlSafe(sql), [2.into()]).await?;
    assert!(path.len() == 2 && path.iter().all(|step| (step.id == 1) == (step.name == "Animals")));

    // By position, for one to three columns.
    let sql = format!("{PATH} SELECT count(*) FROM up");
    let depth: Option<i64> = db.query_one_tuple(AssertSqlSafe(sql), [2.into()]).await?;
    assert_eq!(depth, Some(2));
    Ok(())
}
```

| Method | Returns |
|---|---|
| `query` | every row, by the names of the columns, into a struct that derives `FromQueryResult` or into the model of an entity |
| `query_one` | the first row in the same way, or `None` |
| `query_tuples` | every row by position, up to 12 columns: `(String, i64)`, or `i64` for one column |
| `query_one_tuple` | the first row by position, or `None` |
| `execute` | the number of rows that an `INSERT`, `UPDATE` or `DELETE` changed |

- **Values go in the parameters**, never into the text: `[id.into(), "Ada".into()]`, or `[]` without any.
- **Placeholders are those of the database:** `?` for SQLite and MySQL, `$1` for PostgreSQL. Nothing translates them.
- **Text made at run time** needs `AssertSqlSafe`. It checks nothing: it is your statement that no input of a user is in the text.
- **A function that runs both inside and outside a transaction** takes `&Transaction<MainDb>`, and a caller without one begins one, as above. This is the current recommendation.
- `?` passes a database error on as it is, so `OrmExceptionFilter` answers as for a repository.

Traps:

- A misspelt column is an error for a field `String`, but gives `None` for a field `Option<String>`.
- SQLite reads a missing parameter as `NULL`, without an error.
- Read a count as `i64`. A `u64` count fails on SQLite and PostgreSQL.
- A parameter that the database cannot take is an error, before anything is sent: a `u64` above `i64::MAX` on SQLite and PostgreSQL, or an array on SQLite and MySQL.
- `query_one` and `query_one_tuple` add no `LIMIT`. Add `ORDER BY` and `LIMIT 1` when there can be several rows.
- Inside `transaction`, call `tx.query`, not `db.query`. The latter uses another connection, with the same problem as a repository without `with_transaction`.
- With `MockDatabase`, a tuple reads the columns of a mock row in the order of the alphabet of their names.

## Creating and changing tables

**Not in 0.1.0:** the features `migrations` and `synchronize` come with the next release. 0.1.0 has `migrations_run` only.

Nothing changes the tables unless the options ask for it:

| `TypeOrmModule.forRoot` | `OrmOptions` | Use it for |
|---|---|---|
| `migrations` with `migrationsRun: true` | `migrations::<Migrator>()`, with the feature `migrations` | every database whose rows you want to keep |
| `migrationsRun: true` | `migrations_run(..)` | another tool, such as `sqlx::migrate!`, or SQL that a migration cannot express |
| `synchronize: true` | `synchronize(..)`, with the feature `synchronize` | development and tests only |

They run after connecting and before any other provider can use the database, `synchronize` last. An error stops the start.

### Migrations in Rust

NestJS:

```ts
export class CreateCats1700000000000 implements MigrationInterface {
  async up(runner: QueryRunner) {
    await runner.query('CREATE TABLE cats (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE)');
  }
  async down(runner: QueryRunner) {
    await runner.query('DROP TABLE cats');
  }
}

TypeOrmModule.forRoot({ type: 'sqlite', database: ':memory:', migrations: [CreateCats1700000000000], migrationsRun: true });
```

pravel. The module `pravel_orm::migrations` is the prelude of `sea-orm-migration`, which you do not declare:

```rust
use pravel_orm::migrations::*;
use pravel_orm::{Database, OrmOptions};

/// Creates the table of cats.
#[derive(DeriveMigrationName)]
struct CreateCats;

#[async_trait::async_trait]
impl MigrationTrait for CreateCats {
    /// Creates the table. Fails when the database does.
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let mut table = Table::create();
        table.table("cats").col(pk_auto("id")).col(text_uniq("name"));
        manager.create_table(table).await
    }

    /// Drops the table. Fails when the database does.
    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.drop_table(Table::drop().table("cats").to_owned()).await
    }
}

/// Lists the migrations, the oldest first.
struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    /// Returns every migration of the application.
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(CreateCats)]
    }
}

/// Names the database.
struct MainDb;

/// Migrates at the start, and then reverts the last migration.
#[pravel::main]
async fn main() -> pravel::Result<()> {
    let options = OrmOptions::new("sqlite::memory:").migrations::<Migrator>();
    let db = Database::<MainDb>::connect(&options).await?;
    assert!(SchemaManager::new(db.connection()).has_table("cats").await?);

    // `dataSource.undoLastMigration()`. `run_migrations` is `dataSource.runMigrations()`.
    db.undo_last_migration::<Migrator>().await?;
    assert!(!SchemaManager::new(db.connection()).has_table("cats").await?);
    Ok(())
}
```

- **Give each migration a file of its own**, such as `m20260101_000001_create_cats.rs`: `DeriveMigrationName` takes the name of the file, and the database remembers a migration by that name.
- **Several nodes that start together:** on PostgreSQL the first one migrates and the others wait for it. On MySQL nothing keeps them apart, so call `db.run_migrations::<Migrator>()` from the deployment, before the nodes start.
- On PostgreSQL all pending migrations are one transaction. A statement that cannot run in one, such as `CREATE INDEX CONCURRENTLY`, needs `migrations_run(|db| async move { Ok(Migrator::up(&db, None).await?) })`, which waits for no other node.
- `migrations` takes the place of `migrations_run`: the last call of the two wins.

### `synchronize`

`synchronize` creates what the tables of the listed entities lack: tables, columns, unique keys, indexes and foreign keys. **Use it for development and tests only.**

```rust
use pravel_orm::prelude::*;
use pravel_orm::{Database, OrmOptions, Repository};

/// The table of cats.
mod cat {
    use pravel_orm::prelude::*;

    /// One cat.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "cats")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(unique)]
        pub name: String,
    }

    /// No relations.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Names the database.
struct MainDb;

/// Creates the table from the entity and stores a cat.
#[pravel::main]
async fn main() -> pravel::Result<()> {
    let options = OrmOptions::new("sqlite::memory:").synchronize(|schema| schema.register(cat::Entity));
    let db = Database::<MainDb>::connect(&options).await?;
    let cats: Repository<cat::Entity, MainDb> = db.repository();
    let tom = cats.insert(cat::ActiveModel { name: Set("Tom".to_owned()), ..Default::default() }).await?;
    assert_eq!(tom.name, "Tom");
    Ok(())
}
```

- **List every entity**, also those that a listed one refers to: `.synchronize(|schema| schema.register(User).register(Order))`. NestJS takes them from `entities`.
- **It never drops or changes a table or a column**, where TypeORM does. A column of another type is a warning in the log. It does drop a unique key that the entity does not have any more.
- On SQLite it adds no foreign key to a table that exists.
- Nodes that start together are not kept apart.

## Options

| `TypeOrmModule.forRoot` | `OrmOptions` |
|---|---|
| `url` | `new(url)`: `postgres://`, `mysql://` or `sqlite:` |
| `poolSize` | `max_connections(n)`, 10, and 1 for SQLite |
| `connectTimeoutMS` | `acquire_timeout(..)`, 5 seconds |
| `retryAttempts`, `retryDelay` | `retry_attempts(..)` (10), `retry_delay(..)` (3 seconds) |
| `logging` | `logging(true)`: statements without their values |
| `migrations`, `migrationsRun`, `synchronize` | [Creating and changing tables](#creating-and-changing-tables) |
| `extra` | `connect_options(..)` |

A connection that was idle for a second or more is pinged before a query uses it, so one that the server has closed meanwhile is replaced without an error. A hotter one is used as it is: if the server closed it less than a second after its last use, as at a restart, its next query fails (503 with `OrmExceptionFilter`), and the pool drops it. `connect_options(|options| { options.test_before_acquire(true); })` pings before every query, `test_before_acquire(false)` never, and `test_before_acquire_if_idle_for(..)` sets another threshold.

`Database` also gives the `sqlx` pool (`postgres_pool()` and the others), `ping()` for a [health check](https://github.com/praveldev/terminus) and `begin_with` for an isolation level.

## Differences from NestJS

- List each `Repository<E, O>` in `providers`; there is no `forFeature`. Several databases are several markers.
- `synchronize` takes the entities one by one, and never drops or changes a column. It is a feature of the crate, off by default.
- `SoftDeleteRepository` hides deleted rows; a plain `Repository` shows them, also for an entity with `SoftDelete`.
- `update` takes an active model, not a model: a model turned into one has no changed field, and nothing would be written.
- A dropped transaction rolls back.
- A test replaces `Database<O>` with `override_provider`, and then nothing connects.

## Not supported yet

`autoLoadEntities`, subscribers and listeners of entities, Mongoose and other stores that are not SQL.

## For AI assistants

[skills/pravel-orm](skills/pravel-orm/SKILL.md) is an agent skill: one file with what an assistant needs to use this crate. Copy the folder to `.claude/skills/` of your project, or to the place where your tool looks for skills. Its Rust blocks run as tests. [AGENTS.md](AGENTS.md) is for assistants that work on this repository.

## Contributing

Issues and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md). Report a vulnerability in private, as [SECURITY.md](SECURITY.md) describes. What changed is in the [changelog](CHANGELOG.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in `pravel-orm` by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
