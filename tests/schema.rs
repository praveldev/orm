//! `migration:generate`, `schema:log`, `schema:sync` and `schema:drop` on SQLite files.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

#[path = "common/migrations.rs"]
mod migrations;
#[path = "common/entities.rs"]
#[macro_use]
mod entities;

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use pravel::{ModuleOptions, Result};
use pravel_orm::{
    Entities, OrmOptions,
    cli::Cli,
    migrations::{
        DbBackend, DbErr, MigrationName, MigrationTrait, MigratorTrait, SchemaManager, async_trait,
        run_sql,
    },
    sea_orm,
};
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use entities::{author, book, everything, library};
use migrations::Two;

alone!(before, "people" {
    /// Gets another name.
    pub name: String,
    /// Gets another type.
    pub age: i64,
    /// Becomes optional.
    pub mail: String,
    /// Goes.
    pub old: Option<String>,
});

alone!(after, "people" {
    /// Renamed.
    #[sea_orm(renamed_from = "name")]
    pub title: String,
    /// Another type.
    pub age: String,
    /// Optional now.
    pub mail: Option<String>,
    /// New, optional and unique.
    #[sea_orm(unique)]
    pub nick: Option<String>,
    /// New, with a default.
    #[sea_orm(default_value = 1)]
    pub level: i64,
    /// New, required without a default.
    pub required: String,
});

thread_local! {
    /// What `MainDb` returns. [`run`] creates the modules on the thread of the test.
    static OPTIONS: RefCell<Option<OrmOptions>> = const { RefCell::new(None) };
}

/// The database of the tool.
struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns what the test chose.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(OPTIONS.with_borrow(|options| options.clone()).unwrap())
    }
}

/// A new folder for one test.
fn folder() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder =
        std::env::temp_dir().join(format!("pravel-schema-{}-{number}", std::process::id()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The URL of a database in a file that is created when it is opened.
fn url(file: &Path) -> String {
    let path = file.to_string_lossy().replace('\\', "/");
    format!("sqlite:{path}?mode=rwc")
}

/// Runs a future on the thread of the test.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime.enable_all().build().unwrap().block_on(future)
}

/// Runs statements on the database of `file`, which is created when it is missing.
fn execute<S: AsRef<str>>(file: &Path, statements: &[S]) {
    block_on(async {
        let db = sea_orm::Database::connect(url(file)).await.unwrap();
        for statement in statements {
            db.execute_unprepared(statement.as_ref()).await.unwrap();
        }
        db.close().await.unwrap();
    });
}

/// Returns everything that the database has: what it was made with.
fn schema(file: &Path) -> Vec<String> {
    block_on(async {
        let db = sea_orm::Database::connect(url(file)).await.unwrap();
        let sql = "SELECT type || ' ' || name || ' ' || COALESCE(sql, '') FROM sqlite_master ORDER BY name";
        let rows = db
            .query_all_raw(sea_orm::Statement::from_string(
                db.get_database_backend(),
                sql,
            ))
            .await
            .unwrap();
        let rows = rows.iter().map(|row| row.try_get_by_index(0).unwrap());
        let rows = rows.collect();
        db.close().await.unwrap();
        rows
    })
}

/// Runs a command with `--json` for these options and returns the exit code and the JSON.
fn run(options: &OrmOptions, args: &[&str]) -> (u8, Value) {
    let (code, out, errors) = text(options, &[args, &["--json"]].concat());
    assert_eq!((out.lines().count(), errors.as_str()), (1, ""), "{out}");
    (code, serde_json::from_str(&out).unwrap())
}

/// Runs a command and returns the exit code, the output and the errors.
fn text(options: &OrmOptions, args: &[&str]) -> (u8, String, String) {
    OPTIONS.set(Some(options.clone()));
    let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let cli = Cli::new().database::<MainDb>();
    let code = block_on(cli.run_with(&args, &mut out, &mut errors));
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(errors).unwrap(),
    )
}

/// Options of the database in `file` with these entities.
fn with(file: &Path, register: fn(Entities) -> Entities) -> OrmOptions {
    OrmOptions::new(url(file)).entities(register)
}

/// The statements of a field of the JSON.
fn strings(answer: &Value, field: &str) -> Vec<String> {
    answer[field]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect()
}

/// Returns `table.name` of everything that is left out, in order.
fn left(answer: &Value) -> Vec<String> {
    let mut names: Vec<String> = answer["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .map(|left| {
            let name = left["name"].as_str().unwrap_or("*");
            format!("{}.{name}", left["table"].as_str().unwrap())
        })
        .collect();
    names.sort();
    names
}

/// New tables come in the order of their keys; `up` leaves nothing to write, and `down` brings the start back.
#[test]
fn new_tables_up_and_down() {
    let file = folder().join("db.sqlite");
    execute::<&str>(&file, &[]);
    let options = with(&file, library);
    let (code, first) = run(&options, &["migration:generate"]);
    assert_eq!(code, 0, "{first}");
    let up = strings(&first, "up");
    assert!(
        up.first().unwrap().contains("\"cli_authors {x}\""),
        "{up:?}"
    );
    assert!(schema(&file).is_empty(), "generate changes nothing");
    execute(&file, &up);
    let (code, again) = run(&options, &["migration:generate", "--check"]);
    assert_eq!(code, 0, "{again}");
    assert_eq!((&again["up"], &again["left_out"]), (&json!([]), &json!([])));
    execute(&file, &strings(&first, "down"));
    let rest = schema(&file);
    assert!(rest.iter().all(|line| line.contains("sqlite_")), "{rest:?}");
    let (_, third) = run(&options, &["migration:generate"]);
    assert_eq!(third["up"], first["up"]);
}

/// The tables that `synchronize` makes are not reported as different, for every type of column.
#[test]
fn no_false_difference() {
    let file = folder().join("db.sqlite");
    // Listed twice, added once.
    let options = with(&file, |list| everything(everything(list)));
    let (code, synced) = run(&options, &["schema:sync"]);
    assert_eq!(code, 0, "{synced}");
    assert_eq!(synced["left_out"], json!([]));
    let (code, answer) = run(&options, &["migration:generate", "--check"]);
    assert_eq!(code, 0, "{answer}");
    let (_, log) = run(&options, &["schema:log"]);
    assert_eq!((&log["up"], &log["sync"]), (&json!([]), &json!([])));
}

/// What `migration:generate` writes and names for a table that exists; its `up` and `down` run.
#[test]
fn what_is_written_and_what_is_named_for_a_table_that_exists() {
    let file = folder().join("db.sqlite");
    let (code, synced) = run(
        &with(&file, |l| l.register(before::Entity)),
        &["schema:sync"],
    );
    assert_eq!(code, 0, "{synced}");
    execute(
        &file,
        &[
            "CREATE TABLE other (id integer)",
            "CREATE UNIQUE INDEX mine ON people (mail)",
            "INSERT INTO people (name, age, mail) VALUES ('Ada', 1, 'a')",
        ],
    );
    let start = schema(&file);
    let options = with(&file, |list| list.register(after::Entity));
    let (code, answer) = run(&options, &["migration:generate"]);
    assert_eq!(code, 0, "{answer}");
    let up = strings(&answer, "up");
    let all = up.join("\n");
    assert!(all.contains("RENAME COLUMN \"name\" TO \"title\""), "{all}");
    assert!(all.contains("ADD COLUMN \"nick\""), "{all}");
    assert!(all.contains("ADD COLUMN \"level\""), "{all}");
    assert!(all.contains("idx-people-nick"), "{all}");
    assert!(!all.contains("DROP") && !all.contains("required"), "{all}");
    assert_eq!(
        left(&answer),
        [
            "other.*",
            "people.age",
            "people.mail",
            "people.mine",
            "people.old",
            "people.required"
        ]
    );
    let reasons = answer["left_out"].to_string();
    for hint in [
        "#[column(default = ..)]",
        "#[column(renamed_from = \\\"..\\\")]",
    ] {
        assert!(reasons.contains(hint), "{reasons}");
    }
    execute(&file, &up);
    execute(&file, &strings(&answer, "down"));
    let names = |schema: &[String]| -> Vec<String> {
        schema
            .iter()
            .map(|line| line.splitn(3, ' ').take(2).collect::<Vec<_>>().join(" "))
            .collect()
    };
    assert_eq!(names(&schema(&file)), names(&start));
    let (_, again) = run(&options, &["migration:generate"]);
    assert_eq!(again["up"], answer["up"]);
    let (code, out, _) = text(&options, &["migration:generate"]);
    assert_eq!(code, 0);
    assert!(out.contains("-- left out: people.old: "), "{out}");
}

/// Only things left out: exit code 1 and no statement; a table without an entity does not count for `--check`.
#[test]
fn only_left_out() {
    let file = folder().join("db.sqlite");
    let options = with(&file, |list| list.register(author::Entity));
    run(&options, &["schema:sync"]);
    execute(&file, &["CREATE TABLE other (id integer)"]);
    let (code, answer) = run(&options, &["migration:generate", "--check"]);
    assert_eq!((code, left(&answer)), (0, vec!["other.*".to_owned()]));
    execute(
        &file,
        &["ALTER TABLE \"cli_authors {x}\" ADD COLUMN extra text"],
    );
    for args in [
        &["migration:generate"][..],
        &["migration:generate", "--check"],
    ] {
        let (code, answer) = run(&options, args);
        assert_eq!((code, &answer["up"]), (1, &json!([])), "{answer}");
    }
}

/// `schema:log` names what `schema:sync` then sends, and changes nothing.
#[test]
fn log_shows_what_sync_sends() {
    let file = folder().join("db.sqlite");
    run(
        &with(&file, |l| l.register(before::Entity)),
        &["schema:sync"],
    );
    execute(&file, &["CREATE UNIQUE INDEX mine ON people (mail)"]);
    let start = schema(&file);
    let options = with(&file, |list| {
        list.register(after::Entity).register(author::Entity)
    });
    let (code, log) = run(&options, &["schema:log"]);
    assert_eq!(code, 0, "{log}");
    assert_eq!(schema(&file), start);
    let planned: Vec<Value> = log["sync"].as_array().unwrap().clone();
    let drops: Vec<&Value> = planned.iter().filter(|s| s["drops"] == true).collect();
    assert_eq!(drops.len(), 1, "{planned:?}");
    let (_, out, _) = text(&options, &["schema:log"]);
    assert!(out.contains("-- drops a key\nDROP INDEX"), "{out}");

    let (code, refused) = run(&options, &["schema:sync"]);
    assert_eq!((code, &refused["done"]), (1, &json!(false)), "{refused}");
    let reasons = refused["refused"].as_str().unwrap();
    assert!(reasons.contains("--allow-drops"), "{reasons}");
    assert!(!reasons.contains("--beside-migrations"), "{reasons}");
    assert_eq!(
        schema(&file),
        start,
        "the index made by hand is still there"
    );

    // `required` cannot be added to a table with rows, but this one has none.
    let (code, synced) = run(&options, &["schema:sync", "--allow-drops"]);
    assert_eq!((code, &synced["done"]), (0, &json!(true)), "{synced}");
    assert_eq!(synced.get("refused"), None);
    // The same statements; tables that do not refer to each other come in any order.
    let mut sent: Vec<String> = planned.iter().map(|s| s["sql"].to_string()).collect();
    let mut ran: Vec<String> = synced["statements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|statement| statement["sql"].to_string())
        .collect();
    sent.sort();
    ran.sort();
    assert_eq!(ran, sent);
    assert!(left(&synced).contains(&"people.age".to_owned()), "{synced}");
    let (_, again) = run(&options, &["schema:sync"]);
    assert_eq!(again["statements"], json!([]), "{again}");
}

/// A database with migrations is refused, with all reasons and the whole command in one message.
#[test]
fn sync_refuses_a_database_with_migrations() {
    let file = folder().join("db.sqlite");
    execute::<&str>(&file, &[]);
    let options = with(&file, |l| l.register(author::Entity)).migrator::<Two>();
    let (code, refused) = run(&options, &["schema:sync"]);
    assert_eq!(code, 1, "{refused}");
    let reasons = refused["refused"].as_str().unwrap();
    assert!(
        reasons.contains("`pravel schema:sync --beside-migrations`"),
        "{reasons}"
    );
    assert!(schema(&file).is_empty());
    let (code, synced) = run(&options, &["schema:sync", "--beside-migrations"]);
    assert_eq!(code, 0, "{synced}");

    // The table of the migrations is enough, without a `Migrator` in the options.
    let file = folder().join("db.sqlite");
    execute(&file, &["CREATE TABLE seaql_migrations (version text)"]);
    let start = schema(&file);
    let (code, refused) = run(
        &with(&file, |l| l.register(author::Entity)),
        &["schema:sync"],
    );
    assert_eq!((code, &refused["done"]), (1, &json!(false)), "{refused}");
    assert_eq!(schema(&file), start);
}

/// `generate` waits for the migrations; `log` works and says so.
#[test]
fn pending_migrations() {
    let file = folder().join("db.sqlite");
    execute::<&str>(&file, &[]);
    let options = with(&file, |l| l.register(author::Entity)).migrator::<Two>();
    let (code, answer) = run(&options, &["migration:generate"]);
    assert_eq!(code, 1);
    assert_eq!(
        answer,
        json!({"error": "2 migrations have not run. Run `pravel migration:run` first"})
    );
    let (code, log) = run(&options, &["schema:log"]);
    assert_eq!(code, 0, "{log}");
    assert!(
        strings(&log, "notes").join("").starts_with("2 migrations"),
        "{log}"
    );
    assert!(schema(&file).is_empty());
    run(&options, &["migration:run"]);
    let (code, answer) = run(&options, &["migration:generate"]);
    assert_eq!(code, 0, "{answer}");
    // The tables of the migrations have no entity, and the table that records them is not named.
    assert_eq!(left(&answer), ["cli_first.*", "cli_second.*"]);
}

/// `schema:drop` lists without `--confirm`, refuses another name, and deletes every table with the right one.
#[test]
fn drop_needs_the_name() {
    let file = folder().join("db.sqlite");
    let options = OrmOptions::new(url(&file));
    execute(
        &file,
        &[
            "CREATE TABLE a (id integer PRIMARY KEY AUTOINCREMENT)",
            "CREATE TABLE b (a integer REFERENCES a (id))",
            "INSERT INTO a VALUES (1)",
            "INSERT INTO b VALUES (1)",
        ],
    );
    let start = schema(&file);
    let (code, listed) = run(&options, &["schema:drop"]);
    assert_eq!(
        (code, &listed["tables"], &listed["dropped"]),
        (1, &json!(["a", "b"]), &json!(false))
    );
    let (_, out, _) = text(&options, &["schema:drop"]);
    assert!(
        out.contains("`pravel schema:drop --confirm db.sqlite`"),
        "{out}"
    );
    let (code, wrong) = run(&options, &["schema:drop", "--confirm", "db"]);
    assert_eq!(code, 1);
    assert!(
        wrong["error"].as_str().unwrap().contains("`db.sqlite`"),
        "{wrong}"
    );
    assert_eq!(schema(&file), start);
    let (code, done) = run(&options, &["schema:drop", "--confirm", "db.sqlite"]);
    assert_eq!((code, &done["dropped"]), (0, &json!(true)), "{done}");
    let left = schema(&file);
    assert!(left.iter().all(|line| line.contains("sqlite_")), "{left:?}");
}

/// A driver that was told another file than the URL names drops nothing.
#[test]
fn drop_checks_what_the_driver_opened() {
    let folder = folder();
    let (file, other) = (folder.join("db.sqlite"), folder.join("live.sqlite"));
    execute::<&str>(&file, &[]);
    execute(&other, &["CREATE TABLE kept (id integer)"]);
    let real = other.clone();
    let options = OrmOptions::new(url(&file)).connect_options(move |connect| {
        let real = real.clone();
        connect.map_sqlx_sqlite_opts(move |driver| driver.filename(&real));
    });
    let (code, answer) = run(&options, &["schema:drop", "--confirm", "db.sqlite"]);
    assert_eq!(code, 1, "{answer}");
    assert_eq!(schema(&other).len(), 1);
}

/// A missing file is not created by the commands that need what is in it.
#[test]
fn no_file_is_created() {
    let file = folder().join("db.sqlite");
    let options = with(&file, |l| l.register(author::Entity));
    for args in [
        &["schema:log"][..],
        &["migration:generate"],
        &["schema:drop", "--confirm", "db.sqlite"],
    ] {
        let (code, answer) = run(&options, args);
        assert_eq!(code, 1, "{args:?} {answer}");
        assert!(!file.exists(), "{args:?}");
    }
}

/// `schema:sync` creates a missing file and says so, but not when it refuses because of the migrations.
#[test]
fn sync_and_a_missing_file() {
    let file = folder().join("db.sqlite");
    let options = with(&file, |l| l.register(author::Entity));
    let (code, answer) = run(&options.clone().migrator::<Two>(), &["schema:sync"]);
    assert_eq!(code, 1, "{answer}");
    assert!(!file.exists());
    let (code, answer) = run(&options, &["schema:sync"]);
    assert_eq!((code, &answer["created"]), (0, &json!(true)), "{answer}");
}

/// The statements are said before they are sent, so that they are seen also when one fails.
#[test]
fn sync_says_first_what_it_will_do() {
    let file = folder().join("db.sqlite");
    let options = with(&file, |l| l.register(author::Entity));
    let (code, out, errors) = text(&options, &["schema:sync"]);
    assert_eq!((code, errors.as_str()), (0, ""));
    let create = out.find("CREATE TABLE").unwrap();
    assert!(create < out.find("done").unwrap(), "{out}");
    assert_eq!(out.matches("CREATE TABLE").count(), 1, "{out}");
}

/// An option that is misspelt or does not belong to the command stops it: exit code 2, nothing changed.
#[test]
fn wrong_options() {
    let file = folder().join("db.sqlite");
    execute(&file, &["CREATE TABLE a (id integer)"]);
    let start = schema(&file);
    let options = with(&file, |l| l.register(author::Entity));
    for args in [
        &["schema:sync", "--allow-drop"][..],
        &["schema:sync", "--check"],
        &["schema:log", "--confirm", "db.sqlite"],
        &["schema:drop", "--allow-drops", "--confirm", "db.sqlite"],
        &["schema:drop", "--confirm"],
        &[
            "schema:drop",
            "--confirm",
            "db.sqlite",
            "--confirm",
            "db.sqlite",
        ],
        &["schema:drop", "--write", "--confirm", "db.sqlite"],
        &["migration:run", "--beside-migrations"],
        &["migration:generate", "a-name"],
    ] {
        let (code, answer) = run(&options, args);
        assert_eq!(code, 2, "{args:?} {answer}");
        assert!(answer["error"].is_string(), "{answer}");
    }
    assert_eq!(schema(&file), start);
}

/// Without a list of entities the commands that need one say what to add.
#[test]
fn no_entities() {
    let file = folder().join("db.sqlite");
    let options = OrmOptions::new(url(&file)).migrator::<Two>();
    for command in ["migration:generate", "schema:log", "schema:sync"] {
        let (code, answer) = run(&options, &[command]);
        assert_eq!(code, 1);
        assert!(
            answer["error"].as_str().unwrap().contains(".entities("),
            "{answer}"
        );
    }
    assert!(!file.exists());
}

/// Another machine: `drop` is refused whatever is given and `sync` needs the name, both before connecting.
#[cfg(feature = "postgres")]
#[test]
fn another_machine() {
    let options = OrmOptions::new("postgres://someone:secret@db.invalid/shop")
        .entities(|l| l.register(author::Entity));
    for args in [&["schema:drop"][..], &["schema:drop", "--confirm", "shop"]] {
        let (code, answer) = run(&options, args);
        assert_eq!(code, 1);
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains("this machine only"), "{error}");
    }
    let (code, answer) = run(&options, &["schema:sync"]);
    assert_eq!(
        (code, &answer["done"], &answer["remote"]),
        (1, &json!(false), &json!(true))
    );
    let reasons = answer["refused"].as_str().unwrap();
    assert!(
        reasons.contains("`pravel schema:sync --confirm shop`"),
        "{reasons}"
    );
    assert!(!answer.to_string().contains("secret"));
    let (code, answer) = run(&options, &["schema:sync", "--confirm", "shp"]);
    assert_eq!(code, 1);
    assert!(
        answer["error"].as_str().unwrap().contains("`shop`"),
        "{answer}"
    );
    // A URL given where the name belongs is not repeated.
    let url = "postgres://someone:secret@db.invalid/shop";
    let (code, answer) = run(&options, &["schema:sync", "--confirm", url]);
    assert_eq!(code, 1, "{answer}");
    assert!(!answer.to_string().contains("secret"), "{answer}");
}

/// A migration of [`Written`], made as `migration:generate` writes one.
struct FromSql(sea_orm::DbBackend);

impl MigrationName for FromSql {
    /// Returns its name.
    fn name(&self) -> &str {
        "m1_from_sql"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for FromSql {
    /// Creates two tables. Fails on another kind of database.
    async fn up(&self, manager: &SchemaManager) -> std::result::Result<(), DbErr> {
        let statements = [
            "CREATE TABLE one (id integer)",
            "CREATE TABLE two (id integer)",
        ];
        run_sql(manager, self.0, &statements).await
    }

    /// Drops them.
    async fn down(&self, manager: &SchemaManager) -> std::result::Result<(), DbErr> {
        run_sql(manager, self.0, &["DROP TABLE two", "DROP TABLE one"]).await
    }
}

/// Migrations of statements for SQLite.
struct Written;

impl MigratorTrait for Written {
    /// Returns the one migration.
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(FromSql(DbBackend::Sqlite))]
    }
}

/// The same, written for PostgreSQL.
struct ForAnother;

impl MigratorTrait for ForAnother {
    /// Returns the one migration.
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(FromSql(DbBackend::Postgres))]
    }
}

/// `run_sql` runs its statements up and down, and none of them on another kind of database.
#[test]
fn run_sql_in_a_migration() {
    let file = folder().join("db.sqlite");
    let tables = |file: &Path| -> Vec<String> {
        let all = schema(file).into_iter();
        all.filter(|line| line.starts_with("table one") || line.starts_with("table two"))
            .collect()
    };
    let other = OrmOptions::new(url(&file)).migrator::<ForAnother>();
    let (code, answer) = run(&other, &["migration:run"]);
    assert_eq!(code, 1, "{answer}");
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("written for Postgres"), "{error}");
    assert!(tables(&file).is_empty());
    let options = OrmOptions::new(url(&file)).migrator::<Written>();
    let (code, answer) = run(&options, &["migration:run"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(tables(&file).len(), 2);
    let (code, answer) = run(&options, &["migration:revert"]);
    assert_eq!(code, 0, "{answer}");
    assert!(tables(&file).is_empty());
}

/// A file of the same name in another folder, which the driver was told to open, is not emptied or changed.
#[test]
fn the_same_file_name_in_another_folder() {
    let (file, live) = (folder().join("app.db"), folder().join("app.db"));
    execute::<&str>(&file, &[]);
    execute(&live, &["CREATE TABLE kept (id integer)"]);
    let real = live.clone();
    let options = with(&file, |l| l.register(author::Entity)).connect_options(move |connect| {
        let real = real.clone();
        connect.map_sqlx_sqlite_opts(move |driver| driver.filename(&real));
    });
    let start = schema(&live);
    for args in [
        &["schema:drop", "--confirm", "app.db"][..],
        &["schema:sync"],
    ] {
        let (code, answer) = run(&options, args);
        assert_eq!(code, 1, "{answer}");
        assert!(
            answer["error"].as_str().unwrap().contains("map_sqlx"),
            "{answer}"
        );
    }
    assert_eq!(schema(&live), start);
}

alone!(stamped, "stamped" {
    /// Indexed before, unique now.
    #[sea_orm(unique)]
    pub code: String,
    /// New, with a default that is not a constant.
    #[sea_orm(default_expr = "Expr::current_timestamp()")]
    pub made: DateTime,
    /// New, unique and with a default.
    #[sea_orm(unique, default_value = "none")]
    pub tag: String,
    /// New, in a key of its own, with a default.
    #[sea_orm(unique_key = "slot", default_value = 1)]
    pub slot: i64,
});

/// What would fail half way through a migration is left out, and so is a unique key that an index hides.
#[test]
fn what_cannot_be_added_is_named() {
    let file = folder().join("db.sqlite");
    execute(
        &file,
        &[
            "CREATE TABLE stamped (id integer NOT NULL PRIMARY KEY AUTOINCREMENT, code varchar NOT NULL)",
            "CREATE INDEX \"idx-stamped-code\" ON stamped (code)",
        ],
    );
    let options = with(&file, |list| list.register(stamped::Entity));
    let (code, answer) = run(&options, &["migration:generate"]);
    assert_eq!((code, &answer["up"]), (1, &json!([])), "{answer}");
    let names = left(&answer);
    for name in ["idx-stamped-code", "made", "slot", "tag"] {
        let found = names.iter().any(|left| left.ends_with(name));
        assert!(found, "{name}: {names:?}");
    }
}

/// A foreign key to a table that is neither there nor written is named, and so is the new table that has it.
#[test]
fn a_key_to_a_table_that_is_not_listed() {
    let file = folder().join("db.sqlite");
    execute::<&str>(&file, &[]);
    let options = with(&file, |list| list.register(book::Entity));
    let (code, answer) = run(&options, &["migration:generate"]);
    assert_eq!((code, &answer["up"]), (1, &json!([])), "{answer}");
    assert_eq!(left(&answer), ["cli_books.*"]);
    let reason = answer["left_out"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("`cli_authors {x}`"), "{reason}");
}

/// The statements that undo are printed as comments under their warning, and the JSON has a note.
#[test]
fn down_is_said_to_delete() {
    let file = folder().join("db.sqlite");
    execute::<&str>(&file, &[]);
    let options = with(&file, |list| list.register(author::Entity));
    let (_, out, _) = text(&options, &["migration:generate"]);
    let below = out.split_once("delete the data").unwrap().1;
    assert!(below.contains("\n-- DROP TABLE"), "{out}");
    assert!(!out.contains("\nDROP "), "{out}");
    let (_, answer) = run(&options, &["migration:generate"]);
    assert!(
        strings(&answer, "notes").join("").contains("deletes"),
        "{answer}"
    );
}

/// MySQL: the four commands stop before connecting.
#[cfg(feature = "mysql")]
#[test]
fn mysql_is_refused() {
    let options = OrmOptions::new("mysql://someone:secret@localhost/shop")
        .entities(|l| l.register(author::Entity))
        .migrator::<Two>();
    for command in [
        "migration:generate",
        "schema:log",
        "schema:sync",
        "schema:drop",
    ] {
        let (code, answer) = run(&options, &[command]);
        let expected = format!(
            "`{command}` is for SQLite and PostgreSQL only so far: use the client of MySQL for this database"
        );
        assert_eq!((code, answer), (1, json!({"error": expected})));
    }
}

alone!(placed, "placed" {
    /// Part of a unique key.
    #[sea_orm(unique_key = "place")]
    pub shelf: i32,
    /// Part of a unique key.
    #[sea_orm(unique_key = "place")]
    pub position: i32,
});

/// A plain index on the columns of a unique key: SeaORM sends nothing, and `schema:sync` says what is not done.
#[test]
fn what_sync_does_not_send_is_said() {
    let file = folder().join("db.sqlite");
    execute(
        &file,
        &[
            "CREATE TABLE placed (id integer NOT NULL PRIMARY KEY AUTOINCREMENT, shelf integer NOT NULL, \
             position integer NOT NULL)",
            "CREATE INDEX mine ON placed (shelf, position)",
        ],
    );
    let start = schema(&file);
    let options = with(&file, |list| list.register(placed::Entity));
    let (code, answer) = run(&options, &["schema:sync"]);
    assert_eq!(
        (code, &answer["statements"], &answer["done"]),
        (0, &json!([]), &json!(false)),
        "{answer}"
    );
    let not_done = strings(&answer, "not_done").join("\n");
    assert!(not_done.starts_with("CREATE UNIQUE INDEX"), "{not_done}");
    let (_, out, _) = text(&options, &["schema:sync"]);
    assert!(out.contains("migration:generate"), "{out}");
    assert!(out.contains("CREATE UNIQUE INDEX"), "{out}");
    assert_eq!(schema(&file), start);
}

/// `schema:sync` is not done while a unique key is missing whose name a plain index has.
#[test]
fn a_taken_name_is_not_done() {
    let file = folder().join("db.sqlite");
    execute(
        &file,
        &[
            "CREATE TABLE placed (id integer NOT NULL PRIMARY KEY AUTOINCREMENT, shelf integer NOT NULL, \
             position integer NOT NULL)",
            "CREATE INDEX \"idx-placed-place\" ON placed (shelf)",
        ],
    );
    let options = with(&file, |list| list.register(placed::Entity));
    let (code, synced) = run(&options, &["schema:sync"]);
    assert_eq!((code, &synced["done"]), (0, &json!(false)), "{synced}");
    assert_eq!(left(&synced), ["placed.idx-placed-place"], "{synced}");
}

/// `schema:sync` is not done while a table of SQLite lacks a foreign key, which cannot be added to it.
#[test]
fn a_missing_key_of_sqlite_is_not_done() {
    let file = folder().join("db.sqlite");
    execute(
        &file,
        &[
            "CREATE TABLE \"cli_authors {x}\" (id integer NOT NULL PRIMARY KEY AUTOINCREMENT, name varchar NOT NULL UNIQUE)",
            "CREATE TABLE cli_books (id integer NOT NULL PRIMARY KEY AUTOINCREMENT, author_id bigint NOT NULL, \
             shelf integer NOT NULL, position integer NOT NULL, stock bigint NOT NULL DEFAULT 7)",
        ],
    );
    let (code, synced) = run(&with(&file, library), &["schema:sync"]);
    assert_eq!((code, &synced["done"]), (0, &json!(false)), "{synced}");
    assert!(
        left(&synced).contains(&"cli_books.author_id".to_owned()),
        "{synced}"
    );
}

alone!(unplaced, "placements" {
    /// Gets another name.
    pub name: String,
    /// Gets a unique key.
    #[sea_orm(default_value = 1)]
    pub shelf: i64,
    /// Gets the same key.
    #[sea_orm(default_value = 2)]
    pub position: i64,
});

alone!(placed_by_hand, "placements" {
    /// Renamed.
    #[sea_orm(renamed_from = "name")]
    pub title: String,
    /// In a unique key, with a default.
    #[sea_orm(unique_key = "spot", default_value = 1)]
    pub shelf: i64,
    /// In the same key.
    #[sea_orm(unique_key = "spot", default_value = 2)]
    pub position: i64,
    /// With a text as its default.
    #[sea_orm(column_type = "Text", default_value = "draft")]
    pub state: String,
});

/// The entity of `placed_by_hand` with `#[column]`.
mod placed_by_column {
    use pravel_orm::prelude::*;

    /// One row.
    #[entity("placements")]
    pub struct Placement {
        #[primary_key]
        pub id: i64,
        #[column(renamed_from = "name")]
        pub title: String,
        #[column(unique = "spot", default = 1)]
        pub shelf: i64,
        #[column(unique = "spot", default = 2)]
        pub position: i64,
        #[column(type = "text", default = "draft")]
        pub state: String,
    }
}

/// `#[column]` gives the statements of `#[sea_orm(..)]`, for a new table and for one that exists, and a second
/// comparison finds nothing.
#[test]
fn column_settings_give_the_statements_of_sea_orm() {
    let by_hand: fn(Entities) -> Entities = |list| list.register(placed_by_hand::Entity);
    let by_column: fn(Entities) -> Entities =
        |list| list.register(placed_by_column::placement::Entity);
    for existing in [false, true] {
        let statements = [by_hand, by_column].map(|register| {
            let file = folder().join("db.sqlite");
            execute::<&str>(&file, &[]);
            if existing {
                let options = with(&file, |list| list.register(unplaced::Entity));
                let (code, synced) = run(&options, &["schema:sync"]);
                assert_eq!(code, 0, "{synced}");
            }
            let options = with(&file, register);
            let (code, answer) = run(&options, &["migration:generate"]);
            assert_eq!((code, &answer["left_out"]), (0, &json!([])), "{answer}");
            let up = strings(&answer, "up");
            execute(&file, &up);
            let (code, again) = run(&options, &["migration:generate", "--check"]);
            assert_eq!((code, &again["up"]), (0, &json!([])), "{again}");
            up
        });
        assert_eq!(statements[0], statements[1], "existing: {existing}");
        let all = statements[1].join("\n");
        assert!(all.contains("DEFAULT 'draft'"), "{all}");
        assert_eq!(all.contains("RENAME COLUMN"), existing, "{all}");
    }
}
