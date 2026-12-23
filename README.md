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

## Options

| `TypeOrmModule.forRoot` | `OrmOptions` |
|---|---|
| `url` | `new(url)`: `postgres://`, `mysql://` or `sqlite:` |
| `poolSize` | `max_connections(n)`, 10, and 1 for SQLite |
| `connectTimeoutMS` | `acquire_timeout(..)`, 5 seconds |
| `retryAttempts`, `retryDelay` | `retry_attempts(..)` (10), `retry_delay(..)` (3 seconds) |
| `logging` | `logging(true)`: statements without their values |
| `migrationsRun` | `migrations_run(..)` |
| `extra` | `connect_options(..)` |

A connection that was idle for a second or more is pinged before a query uses it, so one that the server has closed meanwhile is replaced without an error. A hotter one is used as it is: if the server closed it less than a second after its last use, as at a restart, its next query fails (503 with `OrmExceptionFilter`), and the pool drops it. `connect_options(|options| { options.test_before_acquire(true); })` pings before every query, `test_before_acquire(false)` never, and `test_before_acquire_if_idle_for(..)` sets another threshold.

A repository has `find`, `find_by`, `find_one_by`, `find_one_by_id`, `count`, `count_by`, `insert`, `update`, `delete_by_id` and `delete_by`; everything else is SeaORM, with `repository.connection()`; its other traits come from `pravel_orm::sea_orm`, as in `use pravel_orm::sea_orm::{QueryOrder, QuerySelect};`. `Database` also gives the `sqlx` pool (`postgres_pool()` and the others), `ping()` for a [health check](https://github.com/praveldev/terminus) and `begin_with` for an isolation level.

## Differences from NestJS

- List each `Repository<E, O>` in `providers`; there is no `forFeature`. Several databases are several markers.
- There is no `synchronize`: tables change by migrations only. Nodes that start together all run `migrations_run`, so give `sea-orm-migration` a lock of your own, or run it from the deployment.
- `update` takes an active model, not a model: a model turned into one has no changed field, and nothing would be written.
- A dropped transaction rolls back.
- A test replaces `Database<O>` with `override_provider`, and then nothing connects.

## Not supported yet

`synchronize`, `autoLoadEntities`, subscribers and listeners of entities, Mongoose and other stores that are not SQL.

## For AI assistants

[skills/pravel-orm](skills/pravel-orm/SKILL.md) is an agent skill: one file with what an assistant needs to use this crate. Copy the folder to `.claude/skills/` of your project, or to the place where your tool looks for skills. Its Rust blocks run as tests. [AGENTS.md](AGENTS.md) is for assistants that work on this repository.

## Contributing

Issues and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md). Report a vulnerability in private, as [SECURITY.md](SECURITY.md) describes. What changed is in the [changelog](CHANGELOG.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in `pravel-orm` by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
