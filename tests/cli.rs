//! The commands of `pravel_orm::cli::Cli` on SQLite files.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

#[path = "common/migrations.rs"]
mod migrations;

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use pravel::{Module, ModuleOptions, OptionsModule, Result};
use pravel_orm::{Database, OrmOptions, cli::Cli, migrations::*, sea_orm};
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use migrations::{Broken, One, OneWay, Twice, Two};

thread_local! {
    /// What the markers of one test return. [`block_on`] creates the modules on the thread of the test.
    static OPTIONS: RefCell<HashMap<&'static str, OrmOptions>> = RefCell::default();
}

/// Sets what the marker `name` returns.
fn set(name: &'static str, options: OrmOptions) {
    OPTIONS.with_borrow_mut(|map| map.insert(name, options));
}

/// Returns what [`set`] stored for a marker.
fn options_of(name: &str) -> OrmOptions {
    OPTIONS.with_borrow(|map| map.get(name).unwrap().clone())
}

/// The first database of a tool.
struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns what the test chose.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(options_of("MainDb"))
    }
}

/// The settings that [`AuditDb`] reads from its imports, as from a `ConfigModule`.
struct Settings;

impl ModuleOptions for Settings {
    type Options = &'static str;
    type Imports = ();

    /// Returns the name under which the options are stored.
    async fn create((): ()) -> Result<&'static str> {
        Ok("AuditDb")
    }
}

/// The second database of a tool, with a module in its `Imports`.
struct AuditDb;

impl ModuleOptions for AuditDb {
    type Options = OrmOptions;
    type Imports = (Arc<OptionsModule<Settings>>,);

    /// Returns what the test chose, under the name that the import gives.
    async fn create((settings,): Self::Imports) -> Result<OrmOptions> {
        Ok(options_of(*settings.get::<&'static str>()))
    }
}

/// An entity, for `synchronize` to have a table that it could make.
mod user {
    use pravel_orm::prelude::*;

    /// One user.
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "cli_users")]
    pub struct Model {
        /// The key.
        #[sea_orm(primary_key)]
        pub id: i64,
    }

    /// No relations.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

thread_local! {
    /// The text that the migration of [`Quoting`] puts into its error.
    static QUOTED: std::cell::Cell<String> = std::cell::Cell::default();
}

/// A migration whose error quotes [`QUOTED`].
struct Quote;

impl MigrationName for Quote {
    /// Returns its name.
    fn name(&self) -> &str {
        "m6_quote"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Quote {
    /// Always fails.
    async fn up(&self, _manager: &SchemaManager) -> std::result::Result<(), DbErr> {
        let quoted = QUOTED.take();
        QUOTED.set(quoted.clone());
        Err(DbErr::Custom(format!("cannot reach {quoted}")))
    }
}

/// The list of [`Quote`].
struct Quoting;

#[async_trait::async_trait]
impl MigratorTrait for Quoting {
    /// Returns the one migration.
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(Quote)]
    }
}

/// A database whose options cannot be made.
struct FailingDb;

impl ModuleOptions for FailingDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Always fails.
    async fn create((): ()) -> Result<OrmOptions> {
        Err(pravel::InternalServerErrorException::new("set DATABASE_URL").into())
    }
}

/// A new empty folder for the databases of one test.
fn folder() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("pravel-cli-{}-{number}", std::process::id()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The URL of a database in a file that is created when it is opened.
fn url(file: &Path) -> String {
    let path = file.to_string_lossy().replace('\\', "/");
    format!("sqlite:{path}?mode=rwc")
}

/// Options of a database in `file` with the migrations of `M`.
fn options<M: MigratorTrait + 'static>(file: &Path) -> OrmOptions {
    OrmOptions::new(url(file)).migrator::<M>()
}

/// Runs a future on the thread of the test.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime.enable_all().build().unwrap().block_on(future)
}

/// Runs a tool and returns the exit code, the output and the errors.
fn tool(cli: Cli, args: &[&str]) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let code = block_on(cli.run_with(&args, &mut out, &mut errors));
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(errors).unwrap(),
    )
}

/// Runs a tool that has `MainDb` only.
fn main_db(args: &[&str]) -> (u8, String, String) {
    tool(Cli::new().database::<MainDb>(), args)
}

/// Runs a command with `--json` and returns the exit code and the one line of JSON.
fn json_of(command: &str) -> (u8, Value) {
    let (code, out, errors) = main_db(&[command, "--json"]);
    assert_eq!((out.lines().count(), errors.as_str()), (1, ""), "{out}");
    (code, serde_json::from_str(&out).unwrap())
}

/// Returns the tables of a database, without those of SQLite itself.
fn tables(file: &Path) -> Vec<String> {
    block_on(async {
        let db = sea_orm::Database::connect(url(file)).await.unwrap();
        let sql = "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name";
        let statement = sea_orm::Statement::from_string(db.get_database_backend(), sql);
        let rows = db.query_all_raw(statement).await.unwrap();
        let names = rows.iter().map(|row| row.try_get("", "name").unwrap());
        let names = names.collect();
        db.close().await.unwrap();
        names
    })
}

/// CO6, CO11 to CO13: what each command prints and returns, from an empty database to an empty database.
#[test]
fn run_show_and_revert() {
    let file = folder().join("app.db");
    set("MainDb", options::<Two>(&file));
    let target = "MainDb: SQLite database app.db\n";

    // In a wrong folder, `show` and `revert` say so instead of making an empty database.
    for command in ["migration:show", "migration:revert"] {
        let (code, out, errors) = main_db(&[command]);
        assert_eq!((code, out.as_str()), (1, target), "{command}");
        assert!(errors.contains("does not exist: `app.db` in `"), "{errors}");
        let folder = file.parent().unwrap().file_name().unwrap();
        assert!(errors.contains(&*folder.to_string_lossy()), "{errors}");
        assert!(!file.exists(), "{command}");
    }
    std::fs::write(&file, "").unwrap();

    let (code, out, errors) = main_db(&["migration:show"]);
    assert_eq!((code, errors.as_str()), (1, ""));
    assert_eq!(out, format!("{target}[ ] m1_first\n[ ] m2_second\n"));
    // `show` creates nothing, not even the table of the migrations.
    assert_eq!(tables(&file), Vec::<String>::new());

    let (code, out, _) = main_db(&["migration:revert"]);
    assert_eq!((code, out), (0, format!("{target}nothing to revert\n")));
    assert_eq!(tables(&file), Vec::<String>::new());

    let (code, out, _) = main_db(&["migration:run"]);
    assert_eq!(
        (code, out),
        (0, format!("{target}ran m1_first\nran m2_second\n"))
    );
    assert_eq!(
        tables(&file),
        ["cli_first", "cli_second", "seaql_migrations"]
    );

    let (code, out, _) = main_db(&["migration:run"]);
    assert_eq!((code, out), (0, format!("{target}nothing to run\n")));
    let (code, out, _) = main_db(&["migration:show"]);
    assert_eq!(
        (code, out),
        (0, format!("{target}[X] m1_first\n[X] m2_second\n"))
    );

    let (code, out, _) = main_db(&["migration:revert"]);
    assert_eq!((code, out), (0, format!("{target}reverted m2_second\n")));
    assert_eq!(tables(&file), ["cli_first", "seaql_migrations"]);
    let (code, out, _) = main_db(&["migration:revert"]);
    assert_eq!((code, out), (0, format!("{target}reverted m1_first\n")));
    assert_eq!(tables(&file), ["seaql_migrations"]);
}

/// `run` creates a missing file, and says that it did.
#[test]
fn run_says_that_it_created_the_file() {
    let folder = folder();
    let file = folder.join("app.db");
    set("MainDb", options::<One>(&file));
    let (code, out, _) = main_db(&["migration:run"]);
    assert_eq!(code, 0);
    let created = "\ncreated the database file `app.db` in `";
    assert!(out.contains(created), "{out}");
    assert!(!main_db(&["migration:run"]).1.contains("created"));

    set("MainDb", options::<One>(&folder.join("other.db")));
    let (code, answer) = json_of("migration:run");
    assert_eq!((code, &answer["created"]), (0, &json!(true)), "{answer}");

    set("MainDb", options::<Broken>(&folder.join("broken.db")));
    let (code, answer) = json_of("migration:run");
    assert_eq!(code, 1);
    let error = answer["error"].as_str().unwrap();
    assert!(
        error.contains("created the database file `broken.db`"),
        "{error}"
    );
}

/// Revert takes back what ran last, or nothing: not what is last in a list whose order is not the one of the runs.
#[test]
fn a_list_in_another_order_than_the_runs() {
    let file = folder().join("app.db");
    set("MainDb", options::<Two>(&file));
    assert_eq!(main_db(&["migration:run"]).0, 0);
    // As after a merge: `m1_first` ran later than `m2_second`, which is behind it in the list.
    block_on(async {
        let db = sea_orm::Database::connect(url(&file)).await.unwrap();
        db.execute_unprepared(
            "UPDATE seaql_migrations SET applied_at = applied_at + 10 WHERE version = 'm1_first'",
        )
        .await
        .unwrap();
        db.close().await.unwrap();
    });
    let (code, out, errors) = main_db(&["migration:revert"]);
    assert_eq!(
        (code, out.as_str()),
        (1, "MainDb: SQLite database app.db\n")
    );
    assert!(
        errors.starts_with("error: ") && errors.contains("`m1_first` ran after `m2_second`"),
        "{errors}"
    );
    assert!(errors.contains("nothing was reverted"), "{errors}");
    assert_eq!(
        tables(&file),
        ["cli_first", "cli_second", "seaql_migrations"]
    );

    block_on(async {
        let db = Database::<MainDb>::connect(&options::<Two>(&file))
            .await
            .unwrap();
        let error = db.undo_last_migration::<Two>().await.unwrap_err();
        assert!(
            error.to_string().contains("nothing was reverted")
                || format!("{error:?}").contains("nothing was reverted"),
            "{error:?}"
        );
    });
    assert_eq!(
        tables(&file),
        ["cli_first", "cli_second", "seaql_migrations"]
    );
}

/// `Database::run_migrations` and `undo_last_migration` do what the commands do.
#[test]
fn migrations_from_code() {
    let file = folder().join("app.db");
    block_on(async {
        let db = Database::<MainDb>::connect(&OrmOptions::new(url(&file)))
            .await
            .unwrap();
        // Nothing to take back.
        db.undo_last_migration::<Two>().await.unwrap();
        db.run_migrations::<Two>().await.unwrap();
        db.run_migrations::<Two>().await.unwrap();
        db.undo_last_migration::<Two>().await.unwrap();
    });
    assert_eq!(tables(&file), ["cli_first", "seaql_migrations"]);
}

/// Two migrations of one name are refused by every command, before anything runs.
#[test]
fn two_migrations_with_one_name() {
    let file = folder().join("app.db");
    set("MainDb", options::<Twice>(&file));
    std::fs::write(&file, "").unwrap();
    for command in ["migration:run", "migration:revert", "migration:show"] {
        let (code, _, errors) = main_db(&[command]);
        assert_eq!(code, 1, "{command}");
        assert!(
            errors.contains("two migrations are named `m1_first`"),
            "{errors}"
        );
    }
    assert_eq!(tables(&file), Vec::<String>::new());
}

/// An error of `ModuleOptions::create` is printed as that code wrote it.
#[test]
fn options_that_cannot_be_created() {
    let tool_of = || Cli::new().database::<FailingDb>();
    let (code, out, errors) = tool(tool_of(), &["migration:run"]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(errors.contains("set DATABASE_URL"), "{errors}");
    let (code, out, errors) = tool(tool_of(), &["migration:run", "--json"]);
    assert_eq!((code, errors.as_str()), (1, ""));
    let answer: Value = serde_json::from_str(&out).unwrap();
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("set DATABASE_URL")
    );
}

/// A secret that the error of a migration quotes is hidden.
#[test]
fn a_secret_in_the_error_of_a_migration() {
    let file = folder().join("app.db");
    set("MainDb", options::<Quoting>(&file));
    QUOTED.set(url(&file));
    for args in [&["migration:run"][..], &["migration:run", "--json"]] {
        let (code, out, errors) = main_db(args);
        let all = format!("{out}{errors}");
        assert_eq!(code, 1, "{all}");
        assert!(all.contains("cannot reach ***"), "{all}");
        assert!(!all.contains("sqlite:"), "{all}");
    }
}

/// A file named by a URI, as SQLite reads a name that begins with `file:`, is found and opened.
#[test]
fn a_file_named_by_a_uri() {
    let folder = folder();
    let file = folder.join("my app.db");
    std::fs::write(&file, "").unwrap();
    let path = folder.to_string_lossy().replace('\\', "/");
    let root = if path.starts_with('/') { "" } else { "/" };
    let uri = format!("sqlite:file://{root}{path}/my%2520app.db");
    set("MainDb", OrmOptions::new(uri).migrator::<One>());
    let (code, out, errors) = main_db(&["migration:run"]);
    assert_eq!((code, errors.as_str()), (0, ""), "{out}");
    assert_eq!(out, "MainDb: SQLite database my app.db\nran m1_first\n");
    assert_eq!(tables(&file), ["cli_first", "seaql_migrations"]);
}

/// CO15: the exact JSON of each command, with no target line before it.
#[test]
fn json_of_each_command() {
    let file = folder().join("app.db");
    set("MainDb", options::<Two>(&file));
    std::fs::write(&file, "").unwrap();
    let answer =
        |fields: Value| json!({"database": "MainDb", "kind": "SQLite", "migrations": fields});
    let status = |applied: bool| {
        json!([
            {"name": "m1_first", "applied": applied},
            {"name": "m2_second", "applied": applied},
        ])
    };
    let mut pending = answer(status(false));
    pending["pending"] = 2.into();
    assert_eq!(json_of("migration:show"), (1, pending));
    let ran = answer(json!(["m1_first", "m2_second"]));
    assert_eq!(json_of("migration:run"), (0, ran));
    assert_eq!(json_of("migration:run"), (0, answer(json!([]))));
    let mut done = answer(status(true));
    done["pending"] = 0.into();
    assert_eq!(json_of("migration:show"), (0, done));
    assert_eq!(
        json_of("migration:revert"),
        (0, answer(json!(["m2_second"])))
    );
}

/// CO5: the options are all that is used: neither their migrations nor `synchronize` run by themselves.
#[test]
fn nothing_runs_by_itself() {
    let file = folder().join("app.db");
    std::fs::write(&file, "").unwrap();
    let all = OrmOptions::new(url(&file))
        .migrations::<Two>()
        .synchronize(|schema| schema.register(user::Entity));
    set("MainDb", all);
    assert_eq!(main_db(&["migration:show"]).0, 1);
    assert_eq!(tables(&file), Vec::<String>::new());
}

/// CO11: after a failure, the migrations before the failing one have stayed and are named.
#[test]
fn a_failing_migration() {
    let file = folder().join("app.db");
    set("MainDb", options::<Broken>(&file));
    std::fs::write(&file, "").unwrap();
    let (code, out, errors) = main_db(&["migration:run"]);
    assert_eq!(code, 1);
    assert_eq!(out, "MainDb: SQLite database app.db\nran m1_first\n");
    assert!(errors.starts_with("error: "), "{errors}");
    assert!(errors.contains("no such table: missing"), "{errors}");
    assert!(
        errors.ends_with(
            "ran and stays so: m1_first. What the failing migration changed before its error may still be there\n"
        ),
        "{errors}"
    );
    // SQLite has no transaction around a migration, so the text above is true.
    assert_eq!(tables(&file), ["cli_first", "cli_half", "seaql_migrations"]);

    let (code, answer) = json_of("migration:run");
    assert_eq!(code, 1);
    assert_eq!(answer.as_object().unwrap().len(), 1, "{answer}");
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("no migration is recorded as run"), "{error}");
}

/// CO12: a migration without `down` stays recorded.
#[test]
fn a_migration_that_cannot_be_reverted() {
    let file = folder().join("app.db");
    set("MainDb", options::<OneWay>(&file));
    assert_eq!(main_db(&["migration:run"]).0, 0);
    let (code, out, errors) = main_db(&["migration:revert"]);
    assert_eq!(
        (code, out.as_str()),
        (1, "MainDb: SQLite database app.db\n")
    );
    assert!(
        errors.contains("the migration is still recorded as run"),
        "{errors}"
    );
    assert_eq!(main_db(&["migration:show"]).0, 0);
}

/// CO14: a database that had a migration which the list lacks is refused by every command, and not changed.
#[test]
fn a_migration_that_is_not_listed() {
    let file = folder().join("app.db");
    set("MainDb", options::<Two>(&file));
    assert_eq!(main_db(&["migration:run"]).0, 0);
    set("MainDb", options::<One>(&file));
    for command in ["migration:run", "migration:revert", "migration:show"] {
        let (code, _, errors) = main_db(&[command]);
        assert_eq!(code, 1, "{command}");
        assert!(errors.contains("m2_second"), "{errors}");
    }
    assert_eq!(
        tables(&file),
        ["cli_first", "cli_second", "seaql_migrations"]
    );
}

/// CO8: options that name no migrations are refused, and `migrations_run` is not called.
#[test]
fn no_migrator() {
    let file = folder().join("app.db");
    set("MainDb", OrmOptions::new(url(&file)));
    let (code, _, errors) = main_db(&["migration:run"]);
    assert_eq!(code, 1);
    assert!(errors.contains(".migrations::<Migrator>()"), "{errors}");
    assert!(!errors.contains("migrations_run"), "{errors}");

    let run = OrmOptions::new(url(&file)).migrations_run(|_| async { panic!("it must not run") });
    set("MainDb", run);
    let (code, _, errors) = main_db(&["migration:run"]);
    assert_eq!(code, 1);
    assert!(
        errors.contains("`migrations_run` runs a function"),
        "{errors}"
    );
    assert!(!file.exists());
}

/// CO7: which database a command is for, also with a module in the `Imports` of a marker.
#[test]
fn choosing_a_database() {
    let folder = folder();
    let (main, audit) = (folder.join("main.db"), folder.join("audit.db"));
    set("MainDb", options::<One>(&main));
    set("AuditDb", options::<Two>(&audit));
    std::fs::write(&audit, "").unwrap();
    let both = || Cli::new().database::<MainDb>().database::<AuditDb>();

    let (code, out, errors) = tool(both(), &["migration:run"]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(errors.contains("MainDb, AuditDb"), "{errors}");
    let (code, _, errors) = tool(both(), &["migration:run", "--database", "Audit"]);
    assert_eq!(code, 2);
    assert!(errors.contains("MainDb, AuditDb"), "{errors}");
    assert!(errors.contains(".database::<Audit>()"), "{errors}");
    assert!(!main.exists() && tables(&audit).is_empty());

    let (code, out, _) = tool(both(), &["--database", "AuditDb", "migration:run"]);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "AuditDb: SQLite database audit.db\nran m1_first\nran m2_second\n"
    );
    assert!(!main.exists());

    let twice = Cli::new().database::<MainDb>().database::<MainDb>();
    let (code, _, errors) = tool(twice, &["migration:run", "--database", "MainDb"]);
    assert_eq!(code, 2, "{errors}");
    let (code, _, errors) = tool(Cli::new(), &["migration:run"]);
    assert_eq!(code, 1);
    assert!(errors.contains("no database"), "{errors}");
    assert!(!main.exists());
}

/// A command does nothing when any argument is not understood, and the JSON of the mistake is valid.
#[test]
fn wrong_arguments() {
    let file = folder().join("app.db");
    set("MainDb", options::<Two>(&file));
    let wrong: [&[&str]; 14] = [
        &[],
        &["migration:status", "--json"],
        &["migration:run", "--database", ""],
        &["migration"],
        &["migration", "run"],
        &["migration:create", "add-stock"],
        &["migration:run", "--jsno"],
        &["migration:run", "--database"],
        &["migration:run", "--database", "--json"],
        &["migration:run", "--database=MainDb"],
        &[
            "migration:run",
            "--database",
            "MainDb",
            "--database",
            "MainDb",
        ],
        &["migration:run", "now"],
        &["migration:show", "migration:run"],
        &["migration:revert", "--all"],
    ];
    for args in wrong {
        let (code, out, errors) = main_db(args);
        let expects_json = args.contains(&"--json");
        assert_eq!(code, 2, "{args:?}");
        let text = if expects_json {
            let answer: Value = serde_json::from_str(&out).unwrap();
            answer["error"].as_str().unwrap().to_owned()
        } else {
            assert_eq!(out, "", "{args:?}");
            errors
        };
        assert!(text.contains("usage:"), "{args:?}: {text}");
    }
    for args in [&["migration:run", "--help"][..], &["--json", "--help"]] {
        let (code, out, _) = main_db(args);
        assert_eq!(code, 0);
        assert!(out.starts_with("usage:"), "{out}");
    }
    assert!(!file.exists(), "one of them ran");
}

/// CO5: a database in memory is refused.
#[test]
fn a_database_in_memory() {
    set(
        "MainDb",
        OrmOptions::new("sqlite::memory:").migrator::<Two>(),
    );
    let (code, _, errors) = main_db(&["migration:run"]);
    assert_eq!(code, 1);
    assert!(errors.contains("database in memory"), "{errors}");
}

/// CO6: no output has the URL, the user or the password, when the URL is wrong or the server does not answer.
#[test]
fn nothing_secret_is_printed() {
    let urls = [
        "postgres://scott:tiger-password@127.0.0.1:1/shop",
        "mysql://scott:tiger-password@127.0.0.1:1/shop",
        "postgres://scott:tiger-password@[/shop",
        "sqlite://no/such/folder/shop.db?user=scott&password=tiger-password",
        "scott:tiger-password",
    ];
    for url in urls {
        let options = OrmOptions::new(url)
            .migrator::<Two>()
            .acquire_timeout(std::time::Duration::from_millis(300));
        set("MainDb", options);
        for args in [&["migration:run"][..], &["migration:run", "--json"]] {
            let (code, out, errors) = main_db(args);
            let all = format!("{out}{errors}");
            assert_eq!(code, 1, "{url}: {all}");
            for secret in ["scott", "tiger", "127.0.0.1", "://"] {
                // The text for an unknown scheme names the three schemes, and nothing of the URL.
                let named = secret == "://" && all.contains("must start with");
                assert!(named || !all.contains(secret), "{url}: {all}");
            }
        }
    }
}
