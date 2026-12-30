//! The tool behind `pravel migration:run`, `migration:revert` and `migration:show`, the counterpart of the `typeorm`
//! command line with a `DataSource`. It is the body of `examples/orm.rs` of an application.
//!
//! Only the options of a database are created, with the modules in their `Imports`: no other module, no port, and
//! nothing of them runs by itself, neither migrations nor `synchronize`.
//!
//! What is printed names the database, and never its URL or password. Hosts and users are hidden in errors as far as the
//! tool knows them: those of the URL, and those that the driver takes when the URL names none, such as `PGHOST` and
//! `PGUSER`. A host or user that only `map_sqlx_*_opts` sets can appear when connecting fails.
//!
//! - The first line, the refusals of `show` and `revert` and "on this machine" read the URL. A `map_sqlx_*_opts` that
//!   names another database is not seen.
//! - `Imports` are created as at the start: an `OrmModule` among them connects and runs what its own options run.
//! - There is one connection. A migration that opens a transaction of its own and then also uses the `manager` waits
//!   for itself until the `acquire_timeout`.
//! - With `.migrations::<A>().migrator::<B>()` the application runs `A` at its start and this tool runs `B`.
//! - On SQLite and MySQL nothing keeps two runs apart: each may name what the other one did.

use std::{future::Future, io::Write, path::Path, pin::Pin, process::ExitCode, sync::Arc};

use pravel::{AppError, Factory, ModuleOptions, OptionsModule};
use sea_orm::{DatabaseConnection, prelude::Json};

use crate::{
    OrmOptions,
    connect::{self, Kind, Secrets},
    database::marker_name,
    migrations::{AnyMigrator, Direction},
};

/// What the tool says about its arguments.
const USAGE: &str = "\
usage: <command> [--database <name>] [--json]

  migration:run      run the migrations that this database has not had
  migration:revert   take the last one back
  migration:show     list the migrations; exit code 1 when one has not run

--json prints one line of JSON. --help prints this text, also with --json.";

/// A future of this module, which runs on the thread that made it.
type Local<T> = Pin<Box<dyn Future<Output = T>>>;

/// The commands of `pravel migration:..` for the databases of an application (the `typeorm` command line with its
/// `DataSource`). It is the body of `examples/orm.rs`:
///
/// ```no_run
/// # use pravel::{ModuleOptions, Result};
/// # use pravel_orm::{OrmOptions, migrations::*};
/// # struct Migrator;
/// # #[async_trait::async_trait]
/// # impl MigratorTrait for Migrator { fn migrations() -> Vec<Box<dyn MigrationTrait>> { vec![] } }
/// # struct MainDb;
/// # impl ModuleOptions for MainDb {
/// #     type Options = OrmOptions;
/// #     type Imports = ();
/// #     async fn create((): ()) -> Result<OrmOptions> {
/// #         Ok(OrmOptions::new("sqlite:app.db?mode=rwc").migrator::<Migrator>())
/// #     }
/// # }
/// /// Runs the command in the arguments.
/// #[pravel::main]
/// async fn main() -> std::process::ExitCode {
///     pravel_orm::cli::Cli::new().database::<MainDb>().run().await
/// }
/// ```
#[derive(Default)]
pub struct Cli {
    databases: Vec<Entry>,
}

/// One database that the tool knows.
struct Entry {
    /// The name of its marker.
    name: String,
    /// Creates its options.
    load: fn() -> Local<Result<Loaded, AppError>>,
}

/// The options of one database, while what made them is alive.
struct Loaded {
    options: Arc<OrmOptions>,
    /// Closes the modules that made them.
    close: Local<Result<(), AppError>>,
}

/// Creates the options of `O` and the modules in its `Imports`. Fails when one of them does.
fn load<O: ModuleOptions<Options = OrmOptions>>() -> Local<Result<Loaded, AppError>> {
    Box::pin(async {
        let mut app = Factory::create_application_context::<OptionsModule<O>>().await?;
        let options = app.get::<OrmOptions>();
        Ok(Loaded {
            options,
            close: Box::pin(async move { app.close().await }),
        })
    })
}

/// What to do.
#[derive(Clone, Copy)]
enum Command {
    /// `migration:run`
    Run,
    /// `migration:revert`
    Revert,
    /// `migration:show`
    Show,
}

/// The arguments, read.
enum Request {
    /// `--help`
    Help,
    /// A command, and the database that `--database` names.
    Command(Command, Option<String>),
}

/// Reads the arguments. Fails with the reason for anything that is not exactly understood, so that a misspelt argument
/// never leaves a command to run without it.
fn parse(args: &[String]) -> Result<Request, String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(Request::Help);
    }
    let mut command = None;
    let mut database = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let next = match arg.as_str() {
            "--json" => continue,
            "--database" => {
                let name = args
                    .next()
                    .filter(|name| !name.is_empty() && !name.starts_with('-'));
                let name = name.ok_or("`--database` needs the name of a database")?;
                if database.replace(name.clone()).is_some() {
                    return Err("`--database` is given twice".to_owned());
                }
                continue;
            }
            "migration:run" => Command::Run,
            "migration:revert" => Command::Revert,
            "migration:show" => Command::Show,
            other if other.starts_with('-') => return Err(format!("unknown option `{other}`")),
            other if command.is_some() => return Err(format!("unexpected argument `{other}`")),
            other => return Err(format!("unknown command `{other}`")),
        };
        if command.replace(next).is_some() {
            return Err(format!(
                "unexpected argument `{arg}`: one command at a time"
            ));
        }
    }
    let command = command.ok_or("no command")?;
    Ok(Request::Command(command, database))
}

/// What a command has to say.
#[derive(Default)]
struct Outcome {
    /// The exit code.
    code: u8,
    /// The lines for a person.
    lines: Vec<String>,
    /// The fields of the JSON, beside `database` and `kind`.
    fields: Vec<(&'static str, Json)>,
    /// Why it failed. The JSON has nothing else then.
    error: Option<String>,
}

impl Outcome {
    /// A failure with its exit code.
    fn failed(code: u8, error: impl Into<String>) -> Self {
        Self {
            code,
            error: Some(error.into()),
            ..Self::default()
        }
    }
}

impl Cli {
    /// Creates a tool without a database, as `typeorm` without a `-d`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the database that `O` names (the `DataSource` of `-d`). With more than one,
    /// `--database <name of O>` chooses.
    pub fn database<O: ModuleOptions<Options = OrmOptions>>(mut self) -> Self {
        self.databases.push(Entry {
            name: marker_name::<O>(),
            load: load::<O>,
        });
        self
    }

    /// Runs the command in the arguments of the program and returns its exit code: 0, 1 for a failure, 2 for wrong
    /// arguments. Call it inside `#[pravel::main]`. It is the `typeorm` command.
    pub async fn run(self) -> ExitCode {
        let args: Vec<String> = std::env::args_os()
            .skip(1)
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let code = self
            .run_with(&args, &mut std::io::stdout(), &mut std::io::stderr())
            .await;
        ExitCode::from(code)
    }

    /// Does the same as [`run`](Self::run) with other arguments and outputs, for tests. The arguments are those after
    /// the program name. With `--json`, `out` gets one line of JSON, also for a failure. NestJS has no counterpart.
    pub async fn run_with(
        self,
        args: &[String],
        out: &mut (dyn Write + Send),
        errors: &mut (dyn Write + Send),
    ) -> u8 {
        // Looked for before the rest, so that a mistake in the arguments is JSON too.
        let json = args.iter().any(|arg| arg == "--json");
        let outcome = match parse(args) {
            Ok(Request::Help) => {
                // An output that is gone, such as a closed pipe, leaves nothing to tell and nobody to tell it.
                let _ = writeln!(out, "{USAGE}");
                return 0;
            }
            Ok(Request::Command(command, database)) => {
                self.execute(command, database.as_deref(), json, out, errors)
                    .await
            }
            Err(reason) => Outcome::failed(2, format!("{reason}\n\n{USAGE}")),
        };
        if json {
            let object = match outcome.error {
                Some(error) => Json::from_iter([("error", error)]),
                None => Json::from_iter(outcome.fields),
            };
            let _ = writeln!(out, "{object}");
        } else {
            for line in outcome.lines {
                let _ = writeln!(out, "{line}");
            }
            if let Some(error) = outcome.error {
                let _ = writeln!(errors, "error: {error}");
            }
        }
        outcome.code
    }

    /// Returns the database that `wanted` names, or the only one.
    fn choose(&self, wanted: Option<&str>) -> Result<&Entry, Outcome> {
        let names: Vec<&str> = self.databases.iter().map(|e| e.name.as_str()).collect();
        let names = names.join(", ");
        let mut matches = self
            .databases
            .iter()
            .filter(|entry| wanted.is_none_or(|wanted| entry.name == wanted));
        match (matches.next(), matches.next(), wanted) {
            (Some(entry), None, _) => Ok(entry),
            (Some(_), Some(_), None) => Err(Outcome::failed(
                2,
                format!("there are several databases, {names}: choose one with `--database`"),
            )),
            (Some(_), Some(_), Some(wanted)) => Err(Outcome::failed(
                2,
                format!("two databases are named `{wanted}`: rename one of the markers"),
            )),
            (None, _, Some(wanted)) => Err(Outcome::failed(
                2,
                format!(
                    "there is no database `{wanted}`, only: {names}. To add it, add \
                     `.database::<{wanted}>()` to examples/orm.rs"
                ),
            )),
            (None, _, None) => Err(Outcome::failed(
                1,
                "this tool has no database: add `.database::<MainDb>()` to examples/orm.rs",
            )),
        }
    }

    /// Creates the options of the chosen database, runs the command on it and closes what made them.
    async fn execute(
        &self,
        command: Command,
        wanted: Option<&str>,
        json: bool,
        out: &mut (dyn Write + Send),
        errors: &mut (dyn Write + Send),
    ) -> Outcome {
        let entry = match self.choose(wanted) {
            Ok(entry) => entry,
            Err(outcome) => return outcome,
        };
        let loaded = match (entry.load)().await {
            Ok(loaded) => loaded,
            Err(error) => return Outcome::failed(1, error.to_string()),
        };
        let announce = (!json).then_some(out);
        let outcome = on_database(command, &entry.name, &loaded.options, announce)
            .await
            .unwrap_or_else(|error| Outcome::failed(1, error));
        if let Err(error) = loaded.close.await {
            // The command has done its work, or failed with a reason of its own: the exit code stays.
            let _ = writeln!(errors, "warning: {error}");
        }
        outcome
    }
}

/// Names the database on `announce`, connects to it once with one connection, and runs the command. Fails with the
/// reason when the command cannot be run.
async fn on_database(
    command: Command,
    name: &str,
    options: &OrmOptions,
    mut announce: Option<&mut (dyn Write + Send)>,
) -> Result<Outcome, String> {
    let (kind, url) = connect::check_url(&options.url).map_err(|error| error.to_string())?;
    // A file of SQLite is always on this machine, so nothing is said about it.
    let remote = (kind != Kind::Sqlite).then(|| !connect::is_local(kind, &url));
    if let Some(out) = &mut announce {
        let database = connect::database_name(kind, &options.url, &url)
            .unwrap_or_else(|| "whose name is not shown".to_owned());
        let place = match remote {
            Some(true) => ", not on this machine",
            Some(false) => ", on this machine",
            None => "",
        };
        let _ = writeln!(out, "{name}: {} database {database}{place}", kind.name());
        // Before anything happens, so that it is seen which database a command waits for.
        let _ = out.flush();
    }
    if connect::is_temporary(kind, &options.url, &url) {
        return Err(format!(
            "`{name}` is a database in memory: it is empty and gone when the command ends"
        ));
    }
    let Some(migrator) = &options.migrator else {
        let run_only = if options.migrations.is_some() {
            ". `migrations_run` runs a function and does not name them"
        } else {
            ""
        };
        return Err(format!(
            "the options of `{name}` name no migrations: add `.migrations::<Migrator>()` to its `OrmOptions`, or \
             `.migrator::<Migrator>()` when the application shall not run them at its start{run_only}"
        ));
    };
    // With `mode=rwc`, SQLite would make an empty database in a wrong folder, which looks like one without migrations.
    let file = (kind == Kind::Sqlite).then(|| connect::sqlite_path(&options.url));
    let mut missing = None;
    if let Some(path) = file {
        match path.try_exists() {
            Ok(true) => {}
            Ok(false) => missing = Some(path),
            Err(error) => {
                return Err(format!(
                    "whether the database file of `{name}` exists cannot be told: {}: {error}. Check that you may read \
                     the folder",
                    in_folder(&path, &options.url)
                ));
            }
        }
    }
    if let Some(path) = &missing
        && !matches!(command, Command::Run)
    {
        return Err(format!(
            "the database file of `{name}` does not exist: {}. Run the command in the folder in which the application \
             runs, or check the URL. `migration:run` creates the file when the URL has `mode=rwc`",
            in_folder(path, &options.url)
        ));
    }
    let secrets = Secrets::of(&options.url, &url).with_server(kind, &options.url, &url);
    let mut once = options.clone();
    once.retry_attempts = 1;
    once.max_connections = Some(1);
    let db = connect::connect(&once, name)
        .await
        .map_err(|error| secrets.hide_for_command(&error.to_string()))?;
    let secrets = secrets.with_pool(&db);
    let created = missing.filter(|path| matches!(path.try_exists(), Ok(true)));
    if let (Some(path), Some(out)) = (&created, &mut announce) {
        let _ = writeln!(
            out,
            "created the database file {}",
            in_folder(path, &options.url)
        );
    }
    let mut outcome = match command {
        Command::Run => migrate(&**migrator, &db, Direction::Up, kind, &secrets).await,
        Command::Revert => migrate(&**migrator, &db, Direction::Down, kind, &secrets).await,
        Command::Show => show(&**migrator, &db, &secrets).await,
    };
    outcome.fields.extend([
        ("database", Json::from(name)),
        ("kind", Json::from(kind.name())),
    ]);
    if let Some(remote) = remote {
        outcome.fields.push(("remote", remote.into()));
    }
    if let Some(path) = created {
        outcome.fields.push(("created", true.into()));
        if let Some(error) = &mut outcome.error {
            let file = in_folder(&path, &options.url);
            error.push_str(&format!("\nthis command created the database file {file}"));
        }
    }
    // The work is done or has failed; a failure to close adds nothing to it.
    let _ = db.close().await;
    Ok(outcome)
}

/// Returns `` `file` in `folder` ``. The folder is the one of the user, so it may be shown, unless the URL was written
/// with a user and a password.
fn in_folder(path: &Path, url: &str) -> String {
    if !connect::may_name_file(url) {
        return "whose name is not shown".to_owned();
    }
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let folder = path.parent().unwrap_or(path).display();
    format!("`{file}` in `{folder}`")
}

/// `migration:run` and `migration:revert`.
async fn migrate(
    migrator: &dyn AnyMigrator,
    db: &DatabaseConnection,
    direction: Direction,
    kind: Kind,
    secrets: &Secrets,
) -> Outcome {
    let report = match migrator.migrate(db, direction).await {
        Ok(report) => report,
        Err(error) => return Outcome::failed(1, secrets.hide_for_command(&error.to_string())),
    };
    let (verb, nothing) = match direction {
        Direction::Up => ("ran", "nothing to run"),
        Direction::Down => ("reverted", "nothing to revert"),
    };
    let done = report.done.as_deref().unwrap_or_default();
    let mut outcome = Outcome {
        lines: done.iter().map(|name| format!("{verb} {name}")).collect(),
        ..Outcome::default()
    };
    match report.error {
        Some(error) => {
            let left = left_behind(direction, kind, report.done.as_deref());
            outcome.code = 1;
            outcome.error = Some(format!(
                "{}\n{left}",
                secrets.hide_for_command(&error.to_string())
            ));
        }
        None => {
            if done.is_empty() {
                outcome.lines.push(nothing.to_owned());
            }
            let names: Vec<Json> = done.iter().map(|name| name.as_str().into()).collect();
            outcome.fields.push(("migrations", names.into()));
        }
    }
    outcome
}

/// Says what a failed `migration:run` or `migration:revert` left in the database. `done` is what the database records
/// as changed, or `None` when it could not be asked.
fn left_behind(direction: Direction, kind: Kind, done: Option<&[String]>) -> String {
    let Some(done) = done else {
        return "what has changed is not known: look with `pravel migration:show`".to_owned();
    };
    // PostgreSQL has all of it in one transaction.
    let partly = if kind == Kind::Postgres {
        ""
    } else {
        ". What the failing migration changed before its error may still be there"
    };
    if !done.is_empty() {
        let verb = match direction {
            Direction::Up => "ran",
            Direction::Down => "was reverted",
        };
        return format!("{verb} and stays so: {}{partly}", done.join(", "));
    }
    match (kind, direction) {
        (Kind::Postgres, _) => "nothing was changed".to_owned(),
        (_, Direction::Up) => format!("no migration is recorded as run{partly}"),
        (_, Direction::Down) => format!("the migration is still recorded as run{partly}"),
    }
}

/// `migration:show`.
async fn show(migrator: &dyn AnyMigrator, db: &DatabaseConnection, secrets: &Secrets) -> Outcome {
    let status = match migrator.status(db).await {
        Ok(status) => status,
        Err(error) => return Outcome::failed(1, secrets.hide_for_command(&error.to_string())),
    };
    let pending = status.iter().filter(|(_, applied)| !applied).count();
    let mut lines: Vec<String> = status
        .iter()
        .map(|(name, applied)| format!("[{}] {name}", if *applied { 'X' } else { ' ' }))
        .collect();
    if lines.is_empty() {
        lines.push("no migrations".to_owned());
    }
    let migrations: Vec<Json> = status
        .into_iter()
        .map(|(name, applied)| {
            Json::from_iter([("name", Json::from(name)), ("applied", applied.into())])
        })
        .collect();
    Outcome {
        code: u8::from(pending > 0),
        lines,
        fields: vec![
            ("migrations", migrations.into()),
            ("pending", pending.into()),
        ],
        error: None,
    }
}
