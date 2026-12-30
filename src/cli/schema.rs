//! `migration:generate`, `schema:log`, `schema:sync` and `schema:drop`: the commands that look at the tables.

use std::io::Write;

use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, DbErr, Statement, entity::prelude::async_trait,
    prelude::Json, sea_query::DynIden,
};
use sea_orm_migration::{MigrationTrait, MigratorTrait};

use super::{Command, Outcome, query::shown};
use crate::{
    OrmOptions,
    connect::{self, Kind, Secrets},
    diff::{self, LeftOut},
    options::Register,
    synchronize,
};

/// The options of the commands of this module.
#[derive(Default)]
pub(super) struct Flags {
    /// `--check`
    check: bool,
    /// `--allow-drops`
    allow_drops: bool,
    /// `--beside-migrations`
    beside_migrations: bool,
    /// `--confirm <name>`, which `query` reads.
    pub(super) confirm: Option<String>,
}

impl Flags {
    /// Takes `arg` when it is one of the options that only these commands have. Returns whether it was.
    pub(super) fn take(&mut self, arg: &str) -> bool {
        match arg {
            "--check" => self.check = true,
            "--allow-drops" => self.allow_drops = true,
            "--beside-migrations" => self.beside_migrations = true,
            _ => return false,
        }
        true
    }

    /// Tells whether the command may create a file of SQLite that does not exist: `schema:sync` that nothing refuses.
    pub(super) fn may_create(&self, command: &Command, options: &OrmOptions) -> bool {
        let has_migrations = options.migrator.is_some() || options.migrations.is_some();
        matches!(command, Command::Sync) && (self.beside_migrations || !has_migrations)
    }

    /// Fails when an option does not belong to `command`: nothing is left out without a word.
    pub(super) fn fit(&self, command: &Command) -> Result<(), String> {
        let sync = matches!(command, Command::Sync);
        let given = [
            (
                "--check",
                self.check,
                matches!(command, Command::Generate),
                "migration:generate",
            ),
            ("--allow-drops", self.allow_drops, sync, "schema:sync"),
            (
                "--beside-migrations",
                self.beside_migrations,
                sync,
                "schema:sync",
            ),
            (
                "--confirm",
                self.confirm.is_some(),
                sync || matches!(command, Command::Drop),
                "schema:sync, schema:drop and query --write",
            ),
        ];
        match given.iter().find(|(_, given, fits, _)| *given && !fits) {
            Some((flag, _, _, commands)) => Err(format!("`{flag}` belongs to {commands} only")),
            None => Ok(()),
        }
    }
}

/// The database of a command, as far as it is known before connecting.
pub(super) struct Target<'a> {
    /// The kind of the database.
    pub kind: Kind,
    /// The name of its marker.
    pub name: &'a str,
    /// What has to be typed after `--confirm`. `None` when the URL shows no name.
    pub database: Option<String>,
    /// Whether it is a server on another machine.
    pub remote: bool,
    /// Whether `--database` chose it.
    pub is_chosen: bool,
}

impl Target<'_> {
    /// Returns the command to run, with `--confirm` when `confirm` is set.
    fn command(&self, command: &str, flags: &[&str], confirm: bool) -> String {
        let mut text = format!("pravel {command}");
        for flag in flags {
            text.push(' ');
            text.push_str(flag);
        }
        if confirm {
            let name = self.database.as_deref().unwrap_or_default();
            let is_plain = name
                .chars()
                .all(|c| c.is_alphanumeric() || "._-".contains(c));
            let quote = if is_plain { "" } else { "\"" };
            text.push_str(&format!(" --confirm {quote}{name}{quote}"));
        }
        if self.is_chosen {
            text.push_str(&format!(" --database {}", self.name));
        }
        text
    }

    /// Fails unless `--confirm` names this database.
    fn confirmed(&self, given: &str) -> Result<(), String> {
        match &self.database {
            Some(database) if database == given => Ok(()),
            Some(database) => {
                // A URL given by mistake may hold a password.
                let given = if given.contains("://") {
                    String::new()
                } else {
                    format!(" {given}")
                };
                Err(format!(
                    "`--confirm{given}` does not name this database, which is `{database}`: nothing was changed"
                ))
            }
            None => Err(
                "the URL of the database shows no name to confirm: name the database in the URL. Nothing was changed"
                    .to_owned(),
            ),
        }
    }
}

/// Refuses what can be refused from the options and the URL alone. `None` when the command may connect.
pub(super) fn before_connecting(
    command: &Command,
    flags: &Flags,
    options: &OrmOptions,
    target: &Target<'_>,
) -> Option<Outcome> {
    let name = target.name;
    let command_name = match command {
        Command::Generate => "migration:generate",
        Command::Log => "schema:log",
        Command::Sync => "schema:sync",
        Command::Drop => "schema:drop",
        Command::Run | Command::Revert | Command::Show | Command::Query(_) => return None,
    };
    // Never run against a server of MySQL, and two of these change or delete tables.
    if target.kind == Kind::MySql {
        return Some(Outcome::failed(
            1,
            format!(
                "`{command_name}` is for SQLite and PostgreSQL only so far: use the client of {} for this database",
                target.kind.name()
            ),
        ));
    }
    let needs_list = matches!(command, Command::Generate | Command::Log | Command::Sync);
    if needs_list && options.entities.is_none() {
        return Some(Outcome::failed(
            1,
            format!(
                "the options of `{name}` list no entities: add `.entities(|list| list.register(User))` to its \
                 `OrmOptions`"
            ),
        ));
    }
    if matches!(command, Command::Drop) {
        if target.remote {
            return Some(Outcome::failed(
                1,
                "`schema:drop` deletes every table, so it runs for a database on this machine only, and no option \
                 lifts that: the URL names a SQLite file, `localhost`, `127.0.0.1`, `::1` or a socket",
            ));
        }
        if target.database.is_none() {
            return Some(Outcome::failed(
                1,
                "the URL of the database shows no name to confirm: name the database in the URL",
            ));
        }
    }
    if let Some(given) = &flags.confirm
        && let Err(error) = target.confirmed(given)
    {
        return Some(Outcome::failed(1, error));
    }
    if matches!(command, Command::Sync) && target.remote && flags.confirm.is_none() {
        let reason = match &target.database {
            Some(_) => format!(
                "the database is not on this machine. Run `{}`",
                target.command("schema:sync", &sync_flags(flags, false, false), true)
            ),
            None => "the database is not on this machine, and its URL shows no name to confirm: name the database in \
                     the URL"
                .to_owned(),
        };
        return Some(refused(Vec::new(), vec![reason]));
    }
    None
}

/// Returns the options of `schema:sync` that are given, and those that are needed.
fn sync_flags(flags: &Flags, drops: bool, beside: bool) -> Vec<&'static str> {
    let mut given = Vec::new();
    if flags.allow_drops || drops {
        given.push("--allow-drops");
    }
    if flags.beside_migrations || beside {
        given.push("--beside-migrations");
    }
    given
}

/// What a command has to work with.
pub(super) struct Context<'a, 'w> {
    pub db: &'a DatabaseConnection,
    pub options: &'a OrmOptions,
    pub flags: &'a Flags,
    pub target: Target<'a>,
    pub secrets: &'a Secrets,
    /// Where a person reads; `None` with `--json`.
    pub announce: Option<&'a mut (dyn Write + Send + 'w)>,
}

/// Runs `command` on the connected database. Only for the commands of this module. Names of the database in the lines
/// are made safe for a terminal.
pub(super) async fn run(command: Command, mut context: Context<'_, '_>) -> Outcome {
    let result = match command {
        Command::Generate => generate(&context).await,
        Command::Log => log(&context).await,
        Command::Sync => sync(&mut context).await,
        Command::Drop => drop_tables(&context).await,
        Command::Run | Command::Revert | Command::Show | Command::Query(_) => {
            Err(DbErr::Custom("not a command of the schema".to_owned()))
        }
    };
    let mut outcome = result.unwrap_or_else(|error| {
        Outcome::failed(1, context.secrets.hide_for_command(&error.to_string()))
    });
    outcome.lines = outcome.lines.iter().map(|line| shown(line)).collect();
    outcome
}

/// Returns the table that records the migrations.
fn migration_table(options: &OrmOptions) -> String {
    match &options.migrator {
        Some(migrator) => migrator.table(),
        None => "seaql_migrations".to_owned(),
    }
}

/// Returns the entities. Fails when there is no list, which [`before_connecting`] has refused already.
fn register_of(options: &OrmOptions) -> Result<&Register, DbErr> {
    options
        .entities
        .as_ref()
        .ok_or_else(|| DbErr::Custom("no entities are listed".to_owned()))
}

/// Returns how many migrations have not run. 0 without a `Migrator`.
async fn pending(context: &Context<'_, '_>) -> Result<usize, DbErr> {
    let Some(migrator) = &context.options.migrator else {
        return Ok(0);
    };
    let status = migrator.status(context.db).await?;
    Ok(status.iter().filter(|(_, applied)| !applied).count())
}

/// Says that migrations are waiting.
fn waiting(count: usize) -> String {
    if count == 1 {
        "1 migration has not run".to_owned()
    } else {
        format!("{count} migrations have not run")
    }
}

/// Compares the entities with the tables.
async fn compare(context: &Context<'_, '_>) -> Result<diff::Changes, DbErr> {
    let entities = synchronize::entities(context.db, register_of(context.options)?);
    diff::compare(context.db, &entities, &migration_table(context.options)).await
}

/// Returns the lines of what is left out, each a comment of SQL.
fn comments(left: &[LeftOut]) -> impl Iterator<Item = String> {
    left.iter().map(|left| {
        let name = match &left.name {
            Some(name) => format!("{}.{name}", left.table),
            None => left.table.clone(),
        };
        // A name of the database must not end the comment.
        format!("-- left out: {name}: {}", left.reason).replace(char::is_control, " ")
    })
}

/// Returns what is left out, for the JSON.
fn left_out(left: &[LeftOut]) -> Json {
    left.iter()
        .map(|left| {
            Json::from_iter([
                ("table", Json::from(left.table.as_str())),
                ("name", Json::from(left.name.as_deref())),
                ("reason", Json::from(left.reason.as_str())),
            ])
        })
        .collect::<Vec<Json>>()
        .into()
}

/// Returns statements of `synchronize` for the JSON, each with whether it drops something.
fn statements(statements: &[String]) -> Json {
    statements
        .iter()
        .map(|sql| {
            Json::from_iter([
                ("sql", Json::from(sql.as_str())),
                ("drops", synchronize::drops(sql).into()),
            ])
        })
        .collect::<Vec<Json>>()
        .into()
}

/// Returns a statement as a line of a script.
fn script(statement: &str) -> String {
    format!("{statement};")
}

/// Returns strings as an array of JSON.
fn array(texts: &[String]) -> Json {
    texts
        .iter()
        .map(|text| Json::from(text.as_str()))
        .collect::<Vec<Json>>()
        .into()
}

/// `migration:generate`: what a new migration would hold. It changes nothing; the file is written by `pravel`.
async fn generate(context: &Context<'_, '_>) -> Result<Outcome, DbErr> {
    let count = pending(context).await?;
    if count > 0 {
        return Ok(Outcome::failed(
            1,
            format!("{}. Run `pravel migration:run` first", waiting(count)),
        ));
    }
    let changes = compare(context).await?;
    let mut lines: Vec<String> = changes.up.iter().map(|up| script(up)).collect();
    lines.extend(comments(&changes.left_out));
    if !changes.down.is_empty() {
        lines.push(
            "-- down: these undo the above, and delete the data of what they drop".to_owned(),
        );
        lines.extend(
            changes
                .down
                .iter()
                .map(|down| format!("-- {}", script(down))),
        );
    }
    let is_counted = changes.left_out.iter().any(|left| left.is_counted);
    let mut notes = Vec::new();
    if changes.up.is_empty() && !is_counted {
        lines.push("the tables fit the entities".to_owned());
        if is_synchronized(context.options) {
            notes.push(
                "`synchronize` is on, so the application has probably changed the tables already: compare with a \
                 database that only migrations have made"
                    .to_owned(),
            );
        }
    }
    lines.extend(notes.iter().map(|note| format!("-- {note}")));
    let code = if context.flags.check {
        u8::from(!changes.up.is_empty() || is_counted)
    } else {
        // Only things that are left out: no file can be written for them.
        u8::from(changes.up.is_empty() && is_counted)
    };
    if !changes.down.is_empty() {
        notes.push("`down` deletes the data of the tables and columns that it drops".to_owned());
    }
    Ok(Outcome {
        code,
        lines,
        fields: vec![
            ("up", array(&changes.up)),
            ("down", array(&changes.down)),
            ("left_out", left_out(&changes.left_out)),
            ("notes", array(&notes)),
        ],
        error: None,
    })
}

/// Tells whether the start of the application changes the tables.
fn is_synchronized(options: &OrmOptions) -> bool {
    #[cfg(feature = "synchronize")]
    return options.synchronize;
    #[cfg(not(feature = "synchronize"))]
    {
        let _ = options;
        false
    }
}

/// `schema:log`: the statements of `migration:generate` and of `schema:sync`. It changes nothing.
async fn log(context: &Context<'_, '_>) -> Result<Outcome, DbErr> {
    let count = pending(context).await?;
    let changes = compare(context).await?;
    let planned = synchronize::plan(context.db, register_of(context.options)?).await?;
    let mut lines = Vec::new();
    let mut notes = Vec::new();
    if count > 0 {
        notes.push(format!(
            "{}: the statements below may repeat what they do",
            waiting(count)
        ));
        lines.extend(notes.iter().map(|note| format!("-- {note}")));
    }
    let part = |lines: &mut Vec<String>, title: &str, statements: &[String], is_sync: bool| {
        if statements.is_empty() {
            return;
        }
        lines.push(format!("-- {title}"));
        for statement in statements {
            if is_sync && synchronize::drops(statement) {
                lines.push("-- drops a key".to_owned());
            }
            lines.push(script(statement));
        }
    };
    // SeaORM sends the statements of tables that do not refer to each other in any order.
    let sorted = |statements: &[String]| {
        let mut statements = statements.to_vec();
        statements.sort();
        statements
    };
    if sorted(&changes.up) == sorted(&planned) {
        let title = "migration:generate would write, and schema:sync would send";
        part(&mut lines, title, &changes.up, true);
        lines.extend(comments(&changes.left_out));
    } else {
        part(
            &mut lines,
            "migration:generate would write",
            &changes.up,
            false,
        );
        lines.extend(comments(&changes.left_out));
        part(&mut lines, "schema:sync would send", &planned, true);
    }
    if planned.iter().any(|sql| sql.contains(" RENAME COLUMN ")) {
        let note = "after a renamed column the tables are read again: `schema:sync` may send more, such as the unique \
                    key of that column";
        notes.push(note.to_owned());
        lines.push(format!("-- {note}"));
    }
    if changes.up.is_empty() && planned.is_empty() && changes.left_out.is_empty() {
        lines.push("the tables fit the entities".to_owned());
    }
    Ok(Outcome {
        lines,
        fields: vec![
            ("up", array(&changes.up)),
            ("left_out", left_out(&changes.left_out)),
            ("sync", statements(&planned)),
            ("notes", array(&notes)),
        ],
        ..Outcome::default()
    })
}

/// A `schema:sync` that changes nothing, with its reasons.
fn refused(planned: Vec<String>, reasons: Vec<String>) -> Outcome {
    let mut lines: Vec<String> = planned.iter().map(|sql| script(sql)).collect();
    lines.push("nothing was changed:".to_owned());
    lines.extend(reasons.iter().map(|reason| format!("- {reason}")));
    Outcome {
        code: 1,
        lines,
        fields: vec![
            ("statements", statements(&planned)),
            ("done", false.into()),
            ("refused", reasons.join("\n").into()),
            ("left_out", Json::Array(Vec::new())),
        ],
        error: None,
    }
}

/// `schema:sync`: does what the start of the application with `synchronize` does, after it has said what that is.
async fn sync(context: &mut Context<'_, '_>) -> Result<Outcome, DbErr> {
    let register = register_of(context.options)?;
    let flags = context.flags;
    // The driver may have been told another database than the URL names, with `map_sqlx_*_opts`.
    if !is_as_named(context) {
        return Ok(Outcome::failed(
            1,
            format!("{ELSEWHERE}. Nothing was changed"),
        ));
    }
    let planned = synchronize::plan(context.db, register).await?;
    let drops = planned.iter().any(|sql| synchronize::drops(sql));
    let mut reasons = Vec::new();
    let has_migrations = !planned.is_empty()
        && (context.options.migrator.is_some()
            || context.options.migrations.is_some()
            || tables(context.db)
                .await?
                .contains(&migration_table(context.options)));
    let beside = has_migrations && !flags.beside_migrations;
    if beside {
        reasons.push(
            "this database has migrations, and the next `migration:run` fails on tables that are there already. \
             Write a migration with `pravel migration:generate <name>`, or add `--beside-migrations`"
                .to_owned(),
        );
    }
    let unallowed = drops && !flags.allow_drops;
    if unallowed {
        reasons.push(
            "it drops unique keys that no entity declares, those made by hand too: add `--allow-drops`"
                .to_owned(),
        );
    }
    if !reasons.is_empty() {
        let given = sync_flags(flags, unallowed, beside);
        let confirm = flags.confirm.is_some();
        reasons.push(format!(
            "to do it: `{}`",
            context.target.command("schema:sync", &given, confirm)
        ));
        return Ok(refused(planned, reasons));
    }
    let mut sent = Vec::new();
    if !planned.is_empty() {
        // Said before anything is changed.
        if let Some(out) = &mut context.announce {
            for statement in &planned {
                let _ = writeln!(out, "{}", shown(&script(statement)));
            }
            let _ = out.flush();
        }
        let (ran, result) = synchronize::synchronize(context.db, register, flags.allow_drops).await;
        if let Err(error) = result {
            let ran: Vec<String> = ran.iter().map(|sql| script(sql)).collect();
            let ran = if ran.is_empty() {
                "nothing ran before it".to_owned()
            } else {
                format!("these ran before it and stay:\n{}", ran.join("\n"))
            };
            return Ok(Outcome::failed(
                1,
                format!(
                    "{}\n{ran}\nsee `pravel schema:log` for what is left",
                    context.secrets.hide_for_command(&error.to_string())
                ),
            ));
        }
        sent = ran;
    }
    // What was sent after a rename, and so not said before.
    let mut lines: Vec<String> = sent
        .iter()
        .filter(|sql| !planned.contains(sql))
        .map(|sql| format!("also sent, after the rename: {}", script(sql)))
        .collect();
    // SeaORM writes what it does not do into a log that nobody sees here.
    let (left, not_done, is_known) = match compare(context).await {
        Ok(changes) => (changes.left_out, changes.up, true),
        Err(error) => {
            lines.push(format!(
                "-- what is still different cannot be told: {}",
                context.secrets.hide_for_command(&error.to_string())
            ));
            (Vec::new(), Vec::new(), false)
        }
    };
    let is_done = is_known && not_done.is_empty() && !left.iter().any(|left| left.is_lacking);
    let is_all = is_done && !left.iter().any(|left| left.is_counted);
    lines.push(
        match (planned.is_empty(), is_all) {
            (true, true) => "the tables have what synchronize looks at",
            (true, false) => "nothing to send; what is named below is not done",
            (false, true) => "done",
            (false, false) => "done, except what is named below",
        }
        .to_owned(),
    );
    // What the entities need and SeaORM does not send, such as a unique key where a plain index has the columns.
    if !not_done.is_empty() {
        lines.push(
            "-- not sent by synchronize; `pravel migration:generate` writes these:".to_owned(),
        );
        lines.extend(not_done.iter().map(|sql| script(sql)));
    }
    lines.extend(comments(&left));
    let mut fields = vec![
        ("statements", statements(&sent)),
        ("done", is_done.into()),
        ("left_out", left_out(&left)),
    ];
    if !not_done.is_empty() {
        fields.push(("not_done", array(&not_done)));
    }
    Ok(Outcome {
        lines,
        fields,
        ..Outcome::default()
    })
}

/// Returns the tables of the database, without views and those of the database itself. Fails when the database does.
async fn tables(db: &DatabaseConnection) -> Result<Vec<String>, DbErr> {
    let backend = db.get_database_backend();
    let sql = match backend {
        DbBackend::Sqlite => {
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite!_%' ESCAPE '!' \
             ORDER BY name"
        }
        _ => {
            "SELECT tablename::text FROM pg_tables WHERE schemaname = CURRENT_SCHEMA() ORDER BY tablename"
        }
    };
    db.query_all_raw(Statement::from_string(backend, sql))
        .await?
        .iter()
        .map(|row| row.try_get_by_index(0))
        .collect()
}

/// A `Migrator` without a migration, for the work of `migrate fresh`, which drops every table.
struct Empty;

#[async_trait::async_trait]
impl MigratorTrait for Empty {
    /// Returns no migration.
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        Vec::new()
    }

    /// A table of its own, so that dropping it cannot meet one of the application.
    fn migration_table_name() -> DynIden {
        sea_orm::sea_query::IntoIden::into_iden(sea_orm::sea_query::Alias::new(
            "pravel_schema_drop",
        ))
    }
}

/// Said when what the driver opened is not what the URL names.
const ELSEWHERE: &str = "the connection is not to the database that the URL names: look at the `map_sqlx_*_opts` of the \
                         options, and name the database in the URL";

/// Tells whether the driver opened the database that the URL names, where the URL says.
fn is_as_named(context: &Context<'_, '_>) -> bool {
    context.target.database.as_deref().is_some_and(|database| {
        let local = !context.target.remote;
        connect::is_opened_as_named(context.db, &context.options.url, database, local)
    })
}

/// `schema:drop`: deletes every table, after `--confirm` has named the database.
async fn drop_tables(context: &Context<'_, '_>) -> Result<Outcome, DbErr> {
    if context.flags.confirm.is_none() {
        let names = tables(context.db).await?;
        let mut lines: Vec<String> = names
            .iter()
            .map(|name| format!("would drop {name}"))
            .collect();
        if names.is_empty() {
            lines.push("no tables".to_owned());
        }
        if context.db.get_database_backend() == DbBackend::Postgres {
            lines.push(
                "and all types of the schema that belong to no extension, with CASCADE, which also drops what uses them \
                 elsewhere"
                    .to_owned(),
            );
        }
        lines.push(format!(
            "nothing was dropped. To drop them, run `{}`",
            context.target.command("schema:drop", &[], true)
        ));
        return Ok(dropped(1, lines, &names, false));
    };
    // The driver may have been told another database than the URL names, with `map_sqlx_*_opts`.
    if !is_as_named(context) {
        return Ok(Outcome::failed(
            1,
            format!("{ELSEWHERE}. Nothing was dropped"),
        ));
    }
    let names = tables(context.db).await?;
    let fresh = Empty::fresh(context.db).await;
    // Also after an error: `fresh` makes its own table before it drops.
    let uninstalled = Empty::uninstall(context.db).await;
    if let Err(error) = fresh.and(uninstalled) {
        // PostgreSQL drops in one transaction, which an error takes back.
        let is_unchanged = context.db.get_database_backend() == DbBackend::Postgres
            && !names.is_empty()
            && tables(context.db).await.is_ok_and(|left| left == names);
        let left = if is_unchanged {
            "nothing was changed"
        } else {
            "some tables may be gone: run the command without `--confirm` to see those that are left"
        };
        return Ok(Outcome::failed(
            1,
            format!(
                "{}\n{left}",
                context.secrets.hide_for_command(&error.to_string())
            ),
        ));
    }
    let mut lines: Vec<String> = names.iter().map(|name| format!("dropped {name}")).collect();
    if names.is_empty() {
        lines.push("no tables".to_owned());
    }
    Ok(dropped(0, lines, &names, true))
}

/// The answer of `schema:drop`.
fn dropped(code: u8, lines: Vec<String>, names: &[String], is_done: bool) -> Outcome {
    Outcome {
        code,
        lines,
        fields: vec![("tables", array(names)), ("dropped", is_done.into())],
        error: None,
    }
}
