//! `query` on SQLite. Four things together keep it read-only, and each one is needed:
//!
//! - the file is opened read-only, which keeps the data and creates no file;
//! - `query_only` is on, which keeps temporary tables out;
//! - the statement runs inside a transaction, or `VACUUM INTO` would write a copy of the database;
//! - the text is one statement, or it could end the transaction and switch `query_only` off first.

use std::{
    fmt::Write as _,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use sea_orm::{DatabaseConnection, prelude::Json};
use sqlx::{
    AssertSqlSafe, Column, Executor, Row, SqlSafeStr, SqliteConnection, Statement, TypeInfo,
    ValueRef, sqlite::SqliteRow,
};
use url::Url;

use super::{Request, shown};
use crate::{
    OrmOptions,
    cli::Outcome,
    connect::{self, Kind, Secrets},
};

/// How long a statement that only reads may take.
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// The most rows without `--limit`.
const MOST_ROWS: usize = 100;

/// The most bytes of values that are kept.
const MOST_BYTES: usize = 1024 * 1024;

/// The most characters of a value in the table.
const MOST_SHOWN: usize = 80;

/// What to run and how much of the answer to read.
struct Query {
    /// One statement: [`Query::new`] has checked it.
    sql: String,
    write: bool,
    limit: usize,
    /// Only without `write`.
    time_limit: Duration,
}

impl Query {
    /// Returns what to run. Fails when `sql` is not one statement, so that nothing is opened for it.
    fn new(sql: String, write: bool, limit: usize, time_limit: Duration) -> Result<Self, Failure> {
        one_statement(&sql)?;
        Ok(Self {
            sql,
            write,
            limit,
            time_limit,
        })
    }
}

/// One value of a row. JSON alone cannot tell bytes from text, which the table needs.
#[derive(Debug, PartialEq)]
enum Cell {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl Cell {
    /// Reads the value of a column, by the type that the value has. A text that is not UTF-8 is bytes.
    fn read(row: &SqliteRow, index: usize) -> Result<(Self, Option<String>), sqlx::Error> {
        let value = row.try_get_raw(index)?;
        if value.is_null() {
            return Ok((Self::Null, None));
        }
        let kind = value.type_info().name().to_owned();
        let cell = match kind.as_str() {
            "REAL" => Self::Real(row.try_get_unchecked(index)?),
            "BLOB" => Self::Bytes(row.try_get_unchecked(index)?),
            "TEXT" | "DATE" | "TIME" | "DATETIME" => {
                String::from_utf8(row.try_get_unchecked(index)?)
                    .map_or_else(|error| Self::Bytes(error.into_bytes()), Self::Text)
            }
            _ => Self::Integer(row.try_get_unchecked(index)?),
        };
        Ok((cell, Some(kind)))
    }

    /// Returns how much of [`MOST_BYTES`] the value takes.
    fn size(&self) -> usize {
        match self {
            Self::Text(text) => 8 + text.len(),
            Self::Bytes(bytes) => 8 + bytes.len(),
            _ => 8,
        }
    }

    /// Returns the value as `--json` has it.
    fn json(&self) -> Json {
        match self {
            Self::Null => Json::Null,
            Self::Integer(value) => Json::from(*value),
            // SQLite has no `NaN`: it stores `NULL` for it.
            Self::Real(value) if value.is_infinite() => Json::from(if *value > 0.0 {
                "Infinity"
            } else {
                "-Infinity"
            }),
            Self::Real(value) => Json::from(*value),
            Self::Text(text) => Json::from(text.as_str()),
            Self::Bytes(bytes) => Json::from(hex(bytes)),
        }
    }

    /// Returns the value as a line of the table shows it.
    fn table(&self) -> String {
        let text = match self {
            Self::Null => "NULL".to_owned(),
            Self::Integer(value) => value.to_string(),
            // `{:?}` keeps `2.0` a number with a point and writes `1e300` with an exponent.
            Self::Real(value) => format!("{value:?}"),
            Self::Text(text) if text.is_empty() => "''".to_owned(),
            // So that it is not taken for `NULL`.
            Self::Text(text) if text == "NULL" => "'NULL'".to_owned(),
            Self::Text(text) => shown(text),
            Self::Bytes(bytes) => {
                let mut text = hex(bytes.get(..16).unwrap_or(bytes));
                if bytes.len() > 16 {
                    let _ = write!(text, "… ({} bytes)", bytes.len());
                }
                text
            }
        };
        match text.char_indices().nth(MOST_SHOWN) {
            Some((end, _)) => format!("{}…", text.get(..end).unwrap_or(&text)),
            None => text,
        }
    }
}

/// Returns bytes as `\x0aff`.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold("\\x".to_owned(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// The answer to a statement.
#[derive(Debug, Default)]
struct Answer {
    /// The name and the type of each column.
    columns: Vec<(String, String)>,
    rows: Vec<Vec<Cell>>,
    /// Whether there were more rows than were kept.
    has_more: bool,
    /// How many rows the statement changed itself. Only with `write`.
    affected: Option<u64>,
    /// Whether its triggers changed rows while it changed none itself.
    by_triggers: bool,
    /// How much of [`MOST_BYTES`] the rows take.
    bytes: usize,
}

impl Answer {
    /// Adds a row unless a limit is reached, and then notes that there is more. A column without a type gets that of
    /// its first value.
    fn keep(&mut self, row: &SqliteRow, limit: usize) -> Result<(), sqlx::Error> {
        if self.has_more {
            return Ok(());
        }
        if self.rows.len() >= limit {
            self.has_more = true;
            return Ok(());
        }
        let mut cells = Vec::with_capacity(row.len());
        for index in 0..row.len() {
            let (cell, kind) = Cell::read(row, index)?;
            if let Some((column, kind)) = self.columns.get_mut(index).zip(kind)
                && column.1 == "NULL"
            {
                column.1 = kind;
            }
            self.bytes = self.bytes.saturating_add(cell.size());
            cells.push(cell);
        }
        if self.bytes > MOST_BYTES {
            self.has_more = true;
        } else {
            self.rows.push(cells);
        }
        Ok(())
    }

    /// Returns the lines for a person: the table, and how many rows there are or were changed.
    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.columns.is_empty() {
            let mut table = vec![
                self.columns
                    .iter()
                    .map(|(name, _)| Cell::Text(name.clone()).table())
                    .collect::<Vec<_>>(),
            ];
            table.extend(
                self.rows
                    .iter()
                    .map(|row| row.iter().map(Cell::table).collect()),
            );
            let mut widths = vec![0; self.columns.len()];
            for row in &table {
                for (width, text) in widths.iter_mut().zip(row) {
                    *width = (*width).max(text.chars().count());
                }
            }
            lines.extend(table.iter().map(|row| {
                let padded: Vec<String> = row
                    .iter()
                    .zip(&widths)
                    .map(|(text, &width)| format!("{text:width$}"))
                    .collect();
                padded.join(" | ").trim_end().to_owned()
            }));
        }
        let count = |number: u64| {
            if number == 1 {
                "1 row".to_owned()
            } else {
                format!("{number} rows")
            }
        };
        if !self.columns.is_empty() || self.affected.is_none() {
            let mut last = count(self.rows.len() as u64);
            if self.has_more {
                last.push_str(if self.bytes > MOST_BYTES {
                    ", and there are more: the values pass 1 MiB, select less of them"
                } else {
                    ", and there are more: --limit <n>"
                });
            }
            lines.push(last);
        }
        if let Some(affected) = self.affected
            && (affected > 0 || self.columns.is_empty() || self.by_triggers)
        {
            lines.push(format!("{} changed", count(affected)));
        }
        if self.by_triggers {
            lines.push("its triggers changed rows".to_owned());
        }
        lines
    }

    /// Returns the fields of `--json`.
    fn fields(&self) -> Vec<(&'static str, Json)> {
        let columns: Vec<Json> = self
            .columns
            .iter()
            .map(|(name, kind)| Json::from_iter([("name", name.as_str()), ("type", kind.as_str())]))
            .collect();
        let rows: Vec<Json> = self
            .rows
            .iter()
            .map(|row| row.iter().map(Cell::json).collect::<Vec<_>>().into())
            .collect();
        let mut fields = vec![
            ("columns", columns.into()),
            ("rows", rows.into()),
            ("more", self.has_more.into()),
        ];
        fields.extend(self.affected.map(|affected| ("affected", affected.into())));
        if self.by_triggers {
            fields.push(("by_triggers", true.into()));
        }
        fields
    }
}

/// Why a statement did not give an answer.
#[derive(Debug)]
enum Failure {
    /// Something follows the end of the first statement.
    Several,
    /// A character that starts a parameter, outside quotes and comments.
    Parameter(char),
    /// A character with the code 0.
    Nul,
    /// The time limit passed, and whether a single operation of SQLite is still running.
    Timeout(Duration, bool),
    /// The database refused. The second field is the line that says what to do.
    Database(String, Option<&'static str>),
}

/// What to do about a journal that a killed application left: reading it would mean writing.
const START_FIRST: &str =
    "a journal that was left behind has to be applied first: start the application once";

impl std::fmt::Display for Failure {
    /// Writes the text for the user.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Several => f.write_str("one statement at a time: put a script into a migration"),
            Self::Parameter(character) => write!(
                f,
                "`query` takes no parameters: write the value in place of `{character}`, or quote the name"
            ),
            Self::Nul => f.write_str("the statement holds a character with the code 0"),
            Self::Timeout(limit, _) => write!(f, "the statement took longer than {limit:?}"),
            Self::Database(text, None) => f.write_str(text),
            Self::Database(text, Some(hint)) => write!(f, "{text}\n{hint}"),
        }
    }
}

/// Fails when SQLite would see more than one statement in `sql`, or when the text could hide where one ends.
///
/// It knows the quotes and comments of SQLite. Parameters are refused: the name of a Tcl variable, `$a(..)`, may hold
/// a quote or `;`. The error is on the safe side everywhere: what this function does not understand counts as a part
/// of a statement. So a `CREATE TRIGGER` counts as several.
fn one_statement(sql: &str) -> Result<(), Failure> {
    // sqlx loops for ever on the text behind it.
    if sql.contains('\0') {
        return Err(Failure::Nul);
    }
    let mut rest = sql.chars();
    let (mut has_content, mut is_ended) = (false, false);
    while let Some(character) = rest.next() {
        let after = rest.as_str();
        match character {
            ' ' | '\t' | '\n' | '\r' | '\u{c}' => continue,
            '-' if after.starts_with('-') => {
                rest = after.split_once('\n').map_or("", |(_, next)| next).chars();
                continue;
            }
            // `/*` at the very end is not a comment in SQLite.
            '/' if after.len() > 1 && after.starts_with('*') => {
                let body = after.get(1..).unwrap_or_default();
                rest = body.split_once("*/").map_or("", |(_, next)| next).chars();
                continue;
            }
            // An empty statement before the first one is nothing to SQLite either.
            ';' => {
                is_ended = has_content;
                continue;
            }
            _ => {}
        }
        if is_ended {
            return Err(Failure::Several);
        }
        has_content = true;
        match character {
            '\'' | '"' | '`' | '[' => {
                let close = if character == '[' { ']' } else { character };
                // A doubled quote closes and opens again.
                rest.by_ref().find(|&next| next == close);
            }
            '$' | '@' | ':' | '#' | '?' => return Err(Failure::Parameter(character)),
            _ => {}
        }
    }
    Ok(())
}

/// Returns the failure for an error of sqlx. `write` tells whether the statement was allowed to change something.
fn failure(error: &sqlx::Error, query: &Query) -> Failure {
    let code = error.as_database_error().and_then(|error| error.code());
    let code: Option<u32> = code.and_then(|code| code.parse().ok());
    let hint = match code {
        // `SQLITE_INTERRUPT`, from the progress handler at the end of the time.
        Some(9) if !query.write => return Failure::Timeout(query.time_limit, false),
        // `SQLITE_READONLY` itself. Its extended codes say that something else is wrong with the files.
        Some(8) if !query.write => Some("this only reads. To change something, add --write"),
        // `SQLITE_CONSTRAINT` and its extended codes.
        Some(code) if code & 0xff == 19 && query.write => {
            Some("with `OR FAIL`, the rows changed before the error stay")
        }
        _ => None,
    };
    Failure::Database(error.to_string(), hint)
}

/// Runs one statement on a connection of `db`, which is closed afterwards, so that no setting of the statement stays.
/// `db` is opened read-only unless `write` is set.
async fn run(db: &DatabaseConnection, query: &Query) -> Result<Answer, Failure> {
    let is_done = Arc::new(AtomicBool::new(false));
    let work = async {
        let mut connection = db.get_sqlite_connection_pool().acquire().await?;
        connection.close_on_drop();
        if !query.write {
            let (is_done, deadline) = (is_done.clone(), Instant::now() + query.time_limit);
            connection
                .lock_handle()
                .await?
                .set_progress_handler(1000, move || {
                    // Also ends what SQLite computes for a row that nobody waits for any more.
                    !is_done.load(Ordering::Relaxed) && Instant::now() < deadline
                });
            sqlx::raw_sql("PRAGMA query_only = ON; BEGIN")
                .execute(&mut *connection)
                .await?;
        }
        let answer = read(&mut connection, query).await;
        is_done.store(true, Ordering::Relaxed);
        answer
    };
    let answer = if query.write {
        work.await
    } else {
        // Later than the limit of the progress handler, which SQLite does not call inside one long operation.
        let limit = query.time_limit + Duration::from_secs(1);
        match tokio::time::timeout(limit, work).await {
            Ok(answer) => answer,
            Err(_) => return Err(Failure::Timeout(query.time_limit, true)),
        }
    };
    answer.map_err(|error| failure(&error, query))
}

/// Returns the number of rows that the connection has changed since it was opened.
async fn total_changes(connection: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::raw_sql("SELECT total_changes()")
        .fetch_one(connection)
        .await?
        .try_get(0)
}

/// Sends the statement and reads the answer. Without `write` it stops at the first limit; with it, the statement runs
/// to its end, so that the change is whole.
async fn read(connection: &mut SqliteConnection, query: &Query) -> Result<Answer, sqlx::Error> {
    // For the names of the columns of an answer without rows.
    let prepared = (&mut *connection)
        .prepare(AssertSqlSafe(query.sql.clone()).into_sql_str())
        .await?;
    let mut answer = Answer {
        columns: prepared
            .columns()
            .iter()
            .map(|column| {
                (
                    column.name().to_owned(),
                    column.type_info().name().to_owned(),
                )
            })
            .collect(),
        ..Answer::default()
    };
    let before = total_changes(connection).await?;
    // The rows go into `answer` one by one, and what is collected is empty. An error of the closure ends the reading.
    let result = sqlx::query(AssertSqlSafe(query.sql.clone()))
        .try_map(|row: SqliteRow| {
            answer.keep(&row, query.limit)?;
            if answer.has_more && !query.write {
                Err(sqlx::Error::RowNotFound)
            } else {
                Ok(())
            }
        })
        .fetch_all(&mut *connection)
        .await;
    if let Err(error) = result
        && !(answer.has_more && !query.write)
    {
        return Err(error);
    }
    if query.write {
        // `changes()` alone keeps the number of an earlier statement, such as one of `after_connect`.
        let is_changed = total_changes(connection).await? != before;
        let changes: i64 = if !is_changed {
            0
        } else {
            sqlx::raw_sql("SELECT changes()")
                .fetch_one(connection)
                .await?
                .try_get(0)?
        };
        answer.affected = Some(changes.unsigned_abs());
        answer.by_triggers = is_changed && changes == 0;
    }
    Ok(answer)
}

/// Returns the options of the database for one statement: one attempt, one connection, no log of statements. To read,
/// the file is opened read-only and is not created. SeaORM keeps one closure for the options of SQLite, so this one
/// replaces that of `connect_options`, and with it the pragmas, extensions, collations and busy timeout set there.
fn once(options: &OrmOptions, write: bool) -> OrmOptions {
    let mut once = options.clone();
    once.retry_attempts = 1;
    let configure = once.configure.take();
    once.configure = Some(Arc::new(move |connect| {
        if let Some(configure) = &configure {
            configure(connect);
        }
        connect.sqlx_logging(false).max_connections(1);
        if !write {
            connect.map_sqlx_sqlite_opts(|sqlite| {
                // One row at a time: SQLite computes no rows ahead that nobody keeps.
                sqlite
                    .read_only(true)
                    .create_if_missing(false)
                    .row_buffer_size(1)
            });
        }
    }));
    once
}

/// Reads the statement, opens the database `name` and runs it. Fails with the reason.
pub(super) async fn answer(
    request: Request,
    name: &str,
    options: &OrmOptions,
    url: &Url,
) -> Result<Outcome, String> {
    let source = request.source.ok_or("`query` needs a statement")?;
    let limit = request.limit.unwrap_or(MOST_ROWS);
    let query = Query::new(source.read()?, request.write, limit, TIME_LIMIT)
        .map_err(|failure| failure.to_string())?;
    // SQLite is always on this machine and needs no `--confirm`; a name that does not fit is a mistake all the same.
    let database = connect::database_name(Kind::Sqlite, &options.url, url);
    if let Some(confirm) = request.confirm
        && database.as_ref() != Some(&confirm)
    {
        return Err(format!(
            "`--confirm` names another database than `{}`",
            shown(database.as_deref().unwrap_or_default())
        ));
    }
    let secrets = Secrets::of(&options.url, url);
    let db = connect::connect(&once(options, query.write), name)
        .await
        .map_err(|error| {
            let text = secrets.hide_for_command(&error.to_string());
            // `SQLITE_READONLY_ROLLBACK`: what sqlx sends when it connects already meets the journal.
            if text.contains("(code: 776)") {
                format!("{text}\n{START_FIRST}")
            } else {
                text
            }
        })?;
    let result = run(&db, &query).await;
    // A connection that is still busy would be waited for.
    if !matches!(result, Err(Failure::Timeout(_, true))) {
        // The work is done or has failed; a failure to close adds nothing to it.
        let _ = db.close().await;
    }
    let answer = result.map_err(|failure| secrets.hide_for_command(&failure.to_string()))?;
    let mut fields = answer.fields();
    fields.extend([
        ("database", Json::from(name)),
        ("kind", Json::from(Kind::Sqlite.name())),
    ]);
    Ok(Outcome {
        lines: answer.lines(),
        fields,
        ..Outcome::default()
    })
}

#[cfg(test)]
mod tests {
    use sea_orm::ConnectionTrait;

    use super::*;

    /// Opens a database in memory for reading and writing.
    async fn memory() -> DatabaseConnection {
        sea_orm::Database::connect("sqlite::memory:").await.unwrap()
    }

    /// Returns a statement that only reads, with a short time limit.
    fn reading(sql: &str, limit: usize) -> Query {
        Query::new(sql.to_owned(), false, limit, Duration::from_millis(300)).unwrap()
    }

    /// CO26: what is one statement.
    #[test]
    fn what_is_one_statement() {
        for sql in [
            "SELECT 1",
            "SELECT 1;",
            "SELECT 1 ; ;; -- end",
            "SELECT 1; /* ; DELETE */",
            ";SELECT 1",
            "SELECT ';'",
            "SELECT 'it''s;'",
            "SELECT \"a;b\" FROM t",
            "SELECT [a;b]",
            "SELECT `a;b`",
            "SELECT 1 -- ;x",
            "SELECT '--', 1",
            "SELECT '/*', ';' ",
            "SELECT /*/ ; */ 1",
            "SELECT 1 - -1",
            "SELECT j ->> '$.a'",
        ] {
            assert!(one_statement(sql).is_ok(), "{sql}");
        }
        for sql in [
            "SELECT 1; SELECT 2",
            "SELECT 1;x",
            "SELECT 1; '",
            "SELECT 1;/*",
            "SELECT 1;\u{b}",
            "SELECT 1 --\n; DELETE",
            "SELECT '\\'; DELETE FROM t",
            "SELECT $a(')",
            "SELECT :a",
            "SELECT ?1",
            "SELECT @x",
            "SELECT #x",
            "SELECT 1\0",
            "CREATE TRIGGER g AFTER DELETE ON t BEGIN SELECT 1; END",
        ] {
            assert!(one_statement(sql).is_err(), "{sql}");
        }
    }

    /// Random texts with a second statement behind them: whenever `one_statement` accepts one, SQLite, which runs
    /// every statement of a text, does not reach the second.
    #[tokio::test]
    async fn sqlite_agrees_about_the_end() {
        const PARTS: [&str; 30] = [
            "SELECT ", "1", ";", " ", "\n", "'", "\"", "`", "[", "]", "--", "/*", "*/", "*", "/",
            "-", "\\", "x", "a", "$", "(", ")", "\r", "\u{c}", "\u{b}", "\u{feff}", "\u{a0}", ",",
            ".", "@",
        ];
        let db = memory().await;
        db.execute_unprepared("CREATE TABLE p (x)").await.unwrap();
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut accepted = 0;
        for _ in 0..100_000 {
            let mut next = || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed
            };
            // Never empty, or what follows would be the first statement.
            let mut sql = String::from("SELECT ");
            for _ in 0..next() % 9 {
                sql.push_str(PARTS[(next() % PARTS.len() as u64) as usize]);
            }
            sql.push_str("; INSERT INTO p VALUES (1)");
            if one_statement(&sql).is_ok() {
                accepted += 1;
                let _ = db.execute_unprepared(&sql).await;
            }
        }
        assert!(accepted > 1000, "{accepted}");
        let rows = run(&db, &reading("SELECT count(*) FROM p", 1))
            .await
            .unwrap();
        assert_eq!(rows.rows, [[Cell::Integer(0)]]);
    }

    /// CO27: a statement that would not end is ended by SQLite, and what is computed past the last row that is wanted
    /// is not waited for.
    #[tokio::test]
    async fn the_time_limit() {
        const NUMBERS: &str = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n)";
        let db = memory().await;
        let endless = reading(&format!("{NUMBERS} SELECT count(*) FROM n"), 1);
        let error = run(&db, &endless).await.unwrap_err();
        assert!(matches!(error, Failure::Timeout(_, false)), "{error}");
        assert_eq!(error.to_string(), "the statement took longer than 300ms");

        let db = memory().await;
        let mut first = reading(&format!("{NUMBERS} SELECT i FROM n WHERE i <= 2"), 1);
        first.time_limit = Duration::from_secs(20);
        let started = Instant::now();
        let answer = run(&db, &first).await.unwrap();
        db.close().await.unwrap();
        assert_eq!((answer.rows.len(), answer.has_more), (1, true));
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
