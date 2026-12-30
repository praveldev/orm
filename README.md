![Pravel ORM: PostgreSQL, MySQL and SQLite through SeaORM](https://raw.githubusercontent.com/praveldev/orm/main/assets/banner.png)

# Pravel ORM

[![CI](https://github.com/praveldev/orm/actions/workflows/ci.yml/badge.svg)](https://github.com/praveldev/orm/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Rust 1.100+](https://img.shields.io/badge/rust-1.100%2B-orange.svg)](Cargo.toml)

> **Status: in development and not ready for production.** `pravel-orm` is an extension of [Pravel](https://github.com/praveldev/pravel), a Rust framework with the structure of NestJS. Its API may change before 1.0.

`pravel-orm` is the counterpart of `@nestjs/typeorm`, on [SeaORM](https://www.sea-ql.org/SeaORM/). Every Rust block on this page is a doctest, on SQLite in memory. The crate is also tested with PostgreSQL 17. **It has never been run against MySQL.**

```toml
pravel-orm = { version = "0.1.0", features = ["postgres", "tls"] }
```

This is for the next version: the published 0.1.0 does not have the prelude or these features, and there the application also declares `sea-orm = { version = "2", features = ["macros"] }` and imports from `sea_orm`.

No database is on by default: choose `postgres`, `mysql` or `sqlite`, and `tls` for encrypted connections. The other features are those of SeaORM for column types, `with-chrono`, `with-time`, `with-uuid`, `with-json`, `with-rust_decimal` and `with-bigdecimal`, and `mock` for `MockDatabase` in tests; none is on by default. A column type implements serde only with `with-json` too. **For a database on another machine, write `?sslmode=verify-full`** in the URL of PostgreSQL (`ssl-mode=verify_identity` for MySQL): without it the driver may connect without checking who answers.

**Inside `transaction`, each repository needs `with_transaction(tx)`.** One without it uses another connection: it does not see the changes, and they are not rolled back. With one connection, as in SQLite, it waits and fails. The compiler cannot see this.

**List `OrmExceptionFilter`.** Without it an error of the database is a 500, and the log has the `Debug` text of the error, which for PostgreSQL holds values of the row.

## Entities, repositories, a transaction

The application declares no `sea-orm`. The derives of an entity need the name `sea_orm` in scope, which `use pravel_orm::prelude::*;` brings (in each `mod` that derives one); for a SeaORM feature that is not forwarded, declaring `sea-orm` 2.x yourself still works. `Value` is in both `pravel::prelude` and `pravel_orm::prelude`: a file that imports both and uses the name also needs `use pravel::Value;` or `use pravel_orm::sea_orm::Value;`.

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

    /// A real application takes the URL from its settings.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(OrmOptions::new("sqlite::memory:").migrations_run(|db| async move {
            db.execute_unprepared("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)").await?;
            Ok(())
        }))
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

Without macros or modules, connect and ask for a repository:

```rust
use pravel_orm::{Database, OrmOptions};
use pravel_orm::sea_orm::ConnectionTrait;

/// Names the database.
struct MainDb;

/// Connects, asks for a sign of life, and runs a statement in a transaction.
#[pravel::main]
async fn main() -> pravel::Result<()> {
    let db = Database::<MainDb>::connect(&OrmOptions::new("sqlite::memory:")).await?;
    db.ping().await?;
    let tx = db.begin().await?;
    tx.connection().execute_unprepared("CREATE TABLE notes (id INTEGER PRIMARY KEY)").await?;
    tx.commit().await?;
    Ok(())
}
```

## Plain SQL

**Not in 0.1.0:** plain SQL comes with the next release.

Use entities and repositories for simple rows. Use plain SQL for joins, `EXISTS`, `ON CONFLICT` and aggregates. `Database` and `Transaction` both have `query`, `query_one`, `query_tuples`, `query_one_tuple` and `execute`.

NestJS:

```ts
const authors = await dataSource.query(
  'SELECT u.name, count(n.id) AS notes FROM users u LEFT JOIN notes n ON n.user_id = u.id WHERE u.id > ? GROUP BY u.id',
  [0],
);
await dataSource.transaction((manager) =>
  manager.query('INSERT INTO notes (id, user_id) VALUES (?, ?) ON CONFLICT DO NOTHING', [1, 1]),
);
```

pravel. The methods need no macro. The derive `FromQueryResult` is one of SeaORM.

```rust
use pravel_orm::prelude::*;
use pravel_orm::sqlx::AssertSqlSafe;
use pravel_orm::{Database, OrmOptions, Transaction};

/// Names the database.
struct MainDb;

/// A user with the number of their notes, filled by the names of the columns.
#[derive(FromQueryResult)]
struct Author {
    name: String,
    notes: i64,
}

/// Adds a note unless its id is taken, and returns whether it was added. Fails when the database does.
async fn add_note(tx: &Transaction<MainDb>, id: i64, user_id: i64) -> pravel::Result<bool> {
    let sql = "INSERT INTO notes (id, user_id) VALUES (?, ?) ON CONFLICT DO NOTHING";
    Ok(tx.execute(sql, [id.into(), user_id.into()]).await? == 1)
}

/// Creates two tables, adds a note in a transaction, and reads it back with SQL.
#[pravel::main]
async fn main() -> pravel::Result<()> {
    let db = Database::<MainDb>::connect(&OrmOptions::new("sqlite::memory:")).await?;
    db.execute("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)", []).await?;
    db.execute("CREATE TABLE notes (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL)", []).await?;
    db.execute("INSERT INTO users (id, name) VALUES (?, ?)", [1.into(), "Ada".into()]).await?;

    // A caller without a transaction begins one.
    let added = db.transaction(async |tx| add_note(tx, 1, 1).await).await?;
    assert!(added);

    // By name into a struct: the normal form. `AS` names a computed column.
    let authors: Vec<Author> = db
        .query(
            "SELECT u.name, count(n.id) AS notes FROM users u \
             LEFT JOIN notes n ON n.user_id = u.id WHERE u.id > ? GROUP BY u.id",
            [0.into()],
        )
        .await?;
    assert!(authors.iter().all(|author| author.name == "Ada" && author.notes == 1));

    // By position, for one to three columns.
    let has_notes: Option<bool> = db
        .query_one_tuple("SELECT EXISTS(SELECT 1 FROM notes WHERE user_id = ?)", [1.into()])
        .await?;
    assert_eq!(has_notes, Some(true));

    // Text made at run time, from a constant of the application only.
    const VISIBLE: &str = "name <> 'hidden'";
    let sql = format!("SELECT name FROM users WHERE {VISIBLE}");
    let names: Vec<String> = db.query_tuples(AssertSqlSafe(sql), []).await?;
    assert_eq!(names, ["Ada"]);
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
| `migrationsRun: true` | `migrations_run(..)` | another tool, such as `sqlx::migrate!`, or SQL of your own |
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
    db.execute("INSERT INTO cats (name) VALUES (?)", ["Tom".into()]).await?;

    // `dataSource.undoLastMigration()`. `run_migrations` is `dataSource.runMigrations()`.
    db.undo_last_migration::<Migrator>().await?;
    assert!(db.execute("INSERT INTO cats (name) VALUES (?)", ["Tom".into()]).await.is_err());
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

A repository has `find`, `find_by`, `find_one_by`, `find_one_by_id`, `count`, `count_by`, `insert`, `update`, `delete_by_id` and `delete_by`; for joins, `EXISTS`, `ON CONFLICT` and aggregates there is [plain SQL](#plain-sql); other queries are SeaORM, with `repository.connection()`; its other traits come from `pravel_orm::sea_orm`, as in `use pravel_orm::sea_orm::{QueryOrder, QuerySelect};`. The methods of a repository return an error for a `u64` above `i64::MAX` on SQLite and PostgreSQL, also for a lookup by such a key; the queries you run on `connection()` are not checked, and SeaORM panics there. `Database` also gives the `sqlx` pool (`postgres_pool()` and the others), `ping()` for a [health check](https://github.com/praveldev/terminus) and `begin_with` for an isolation level.

## Differences from NestJS

- List each `Repository<E, O>` in `providers`; there is no `forFeature`. Several databases are several markers.
- `synchronize` takes the entities one by one, and never drops or changes a column. It is a feature of the crate, off by default.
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
