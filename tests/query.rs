//! `query` of `pravel_orm::cli::Cli` on SQLite files. After a statement that only reads, the bytes and the names of
//! the files are what they were before.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

use pravel::{ModuleOptions, Result};
use pravel_orm::{OrmOptions, cli::Cli, sea_orm};
use sea_orm::{ConnectionTrait, DatabaseConnection, sqlx};
use serde_json::{Value, json};

thread_local! {
    /// What the marker of one test returns. [`block_on`] creates the modules on the thread of the test.
    static OPTIONS: RefCell<Option<OrmOptions>> = const { RefCell::new(None) };
}

/// The database of the tool.
struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns what the test chose.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(OPTIONS.with_borrow(|options| options.clone().unwrap()))
    }
}

/// A new empty folder for the databases of one test.
fn folder() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("pravel-query-{}-{number}", std::process::id()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A path as SQL and URLs take it.
fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The URL of a database in a file that is created when it is opened.
fn url(file: &Path) -> String {
    format!("sqlite:{}?mode=rwc", slashes(file))
}

/// Runs a future on the thread of the test.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime.enable_all().build().unwrap().block_on(future)
}

/// Opens a database as an application does, in WAL mode when asked.
async fn application(file: &Path, is_wal: bool) -> DatabaseConnection {
    let mut connect = sea_orm::ConnectOptions::new(url(file));
    connect.max_connections(1);
    if is_wal {
        connect.map_sqlx_sqlite_opts(|sqlite| {
            sqlite.journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        });
    }
    sea_orm::Database::connect(connect).await.unwrap()
}

/// Runs statements on a database and closes it.
fn execute(file: &Path, statements: &[&str]) {
    block_on(async {
        let db = application(file, false).await;
        for sql in statements {
            db.execute_unprepared(sql).await.unwrap();
        }
        db.close().await.unwrap();
    });
}

/// Makes a folder with a database `main.db` of three rows and a second one, `other.db`.
fn databases() -> (PathBuf, PathBuf) {
    let folder = folder();
    for name in ["main.db", "other.db"] {
        execute(
            &folder.join(name),
            &[
                "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT UNIQUE)",
                "INSERT INTO t VALUES (1, 'a'), (2, 'b'), (3, 'c')",
            ],
        );
    }
    let file = folder.join("main.db");
    OPTIONS.set(Some(OrmOptions::new(url(&file))));
    (folder, file)
}

/// Returns every file of a folder with its bytes.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(entry.path()).unwrap())
        })
        .collect()
}

/// Runs the tool and returns the exit code, the output and the errors.
fn tool(args: &[&str]) -> (u8, String, String) {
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

/// Runs `query` with `--json` and returns the exit code and the one line of JSON.
fn query(args: &[&str]) -> (u8, Value) {
    let (code, out, errors) = tool(&[&["query", "--json"], args].concat());
    assert_eq!((out.lines().count(), errors.as_str()), (1, ""), "{out}");
    (code, serde_json::from_str(&out).unwrap())
}

/// Returns the rows of a statement that must succeed.
fn rows(sql: &str) -> Value {
    let (code, answer) = query(&[sql]);
    assert_eq!(code, 0, "{sql}: {answer}");
    answer["rows"].clone()
}

/// CO27: each statement is refused or harmless, and no byte and no name of a file changes. `{dir}` is the folder.
#[test]
fn nothing_changes_when_reading() {
    // `true`: an error. `false`: it runs, and what it sets ends with the connection.
    const STATEMENTS: &[(&str, bool)] = &[
        ("DELETE FROM t", true),
        ("UPDATE t SET name = 'x'", true),
        ("INSERT INTO t VALUES (9, 'z')", true),
        ("DROP TABLE t", true),
        ("CREATE TABLE u (x)", true),
        ("CREATE VIEW v AS SELECT 1", true),
        ("DELETE FROM t RETURNING *", true),
        ("WITH x AS (SELECT 1) DELETE FROM t", true),
        (
            "WITH x AS (SELECT 4) INSERT INTO t SELECT *, 'd' FROM x RETURNING *",
            true,
        ),
        (
            "WITH x AS (DELETE FROM t RETURNING *) SELECT * FROM x",
            true,
        ),
        ("EXPLAIN DELETE FROM t", false),
        ("EXPLAIN QUERY PLAN DELETE FROM t", false),
        ("PRAGMA query_only = OFF; DELETE FROM t", true),
        ("COMMIT; DELETE FROM t", true),
        ("COMMIT; VACUUM INTO '{dir}/stolen.db'", true),
        (
            "COMMIT; PRAGMA query_only = OFF; VACUUM INTO '{dir}/stolen.db'",
            true,
        ),
        ("SELECT 1; SELECT 2", true),
        ("PRAGMA query_only = 0", false),
        ("PRAGMA user_version = 1", true),
        ("PRAGMA application_id = 5", true),
        ("PRAGMA schema_version = 99", true),
        ("PRAGMA journal_mode = WAL", true),
        ("PRAGMA journal_mode = OFF", false),
        ("PRAGMA page_size = 8192", false),
        ("PRAGMA auto_vacuum = FULL", false),
        ("PRAGMA writable_schema = ON", false),
        (
            "UPDATE sqlite_schema SET sql = 'CREATE TABLE t (x)' WHERE name = 't'",
            true,
        ),
        ("PRAGMA incremental_vacuum(10)", true),
        ("PRAGMA wal_checkpoint(TRUNCATE)", false),
        ("PRAGMA optimize", true),
        ("PRAGMA locking_mode = EXCLUSIVE", false),
        ("PRAGMA temp_store_directory = '{dir}'", false),
        ("PRAGMA data_store_directory = '{dir}'", false),
        ("PRAGMA foreign_keys = OFF", false),
        ("EXPLAIN PRAGMA query_only = OFF", false),
        ("ANALYZE", true),
        ("REINDEX", true),
        ("VACUUM", true),
        ("VACUUM INTO '{dir}/copy.db'", true),
        ("vacuum/**/main/**/into/**/'{dir}/copy.db'", true),
        ("\u{feff}VACUUM INTO '{dir}/copy.db'", true),
        ("-- c\n /* d */ ; VACUUM INTO '{dir}/copy.db'", true),
        ("ATTACH '{dir}/new.db' AS n", true),
        ("ATTACH 'file:{dir}/new.db?mode=rwc' AS n", true),
        ("ATTACH '{dir}/other.db' AS o", false),
        ("ATTACH 'file:{dir}/other.db?mode=rw' AS o", true),
        ("ATTACH '' AS scratch", false),
        ("ATTACH ':memory:' AS m", false),
        ("DETACH main", true),
        ("CREATE TEMP TABLE scratch (x)", true),
        ("CREATE TEMP VIEW t AS SELECT 'shadow'", true),
        (
            "CREATE TEMP TRIGGER g AFTER DELETE ON main.t BEGIN SELECT 1; END",
            true,
        ),
        ("CREATE VIRTUAL TABLE temp.f USING fts5(x)", true),
        ("SELECT load_extension('{dir}/x.dll')", true),
        ("SELECT writefile('{dir}/w.txt', 'x')", true),
        ("SELECT fts3_tokenizer('simple', x'00')", true),
        ("SELECT * FROM pragma_optimize", true),
        ("BEGIN IMMEDIATE", true),
        ("BEGIN EXCLUSIVE", true),
        ("COMMIT", false),
        ("END", false),
        ("ROLLBACK", false),
        ("SAVEPOINT s", false),
        ("SELECT $a('); VACUUM INTO '{dir}/copy.db' --'", true),
        ("SELECT @a(--); VACUUM INTO '{dir}/copy.db'", true),
        ("SELECT ?1$a('); VACUUM INTO '{dir}/copy.db' --'", true),
        ("SELECT 1\0; VACUUM INTO '{dir}/copy.db'", true),
        ("SELECT 1;\u{b}VACUUM INTO '{dir}/copy.db'", true),
        ("-- nothing", false),
        ("SELECT 1 /*", true),
        ("", true),
    ];
    let (folder, _) = databases();
    let before = files(&folder);
    for &(sql, fails) in STATEMENTS {
        let sql = sql.replace("{dir}", &slashes(&folder));
        // After `--file` or alone, a text that begins with `--` would be an option.
        let (code, answer) = if sql.starts_with("--") {
            let file = folder.with_extension("sql");
            std::fs::write(&file, &sql).unwrap();
            query(&["--file", &slashes(&file)])
        } else {
            query(&[&sql])
        };
        assert_eq!(code, u8::from(fails), "{sql:?}: {answer}");
        assert!(files(&folder) == before, "{sql:?} changed a file");
    }
    assert_eq!(rows("SELECT count(*) FROM t"), json!([[3]]));
}

/// The closure of `connect_options` does not reach a connection that only reads, whatever it sets, and no callback
/// of the application writes on it.
#[test]
fn connect_options_change_nothing() {
    let (folder, file) = databases();
    let before = files(&folder);
    OPTIONS.set(Some(
        OrmOptions::new(url(&file))
            .logging(true)
            .connect_options(|connect| {
                connect.map_sqlx_sqlite_opts(|sqlite| {
                    sqlite
                        .read_only(false)
                        .create_if_missing(true)
                        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
                        .pragma("user_version", "7")
                });
                connect.sqlx_logging(true).max_connections(8);
            }),
    ));
    assert_eq!(rows("SELECT count(*) FROM t"), json!([[3]]));
    assert_eq!(query(&["DELETE FROM t"]).0, 1);
    assert!(files(&folder) == before);

    OPTIONS.set(Some(OrmOptions::new(url(&file)).connect_options(
        |connect| {
            connect.after_connect(|db| {
                Box::pin(async move { db.execute_unprepared("DELETE FROM t").await.map(|_| ()) })
            });
        },
    )));
    assert_eq!(query(&["SELECT 1"]).0, 1);
    assert!(files(&folder) == before);
}

/// The exact JSON and the table: every kind of value, two columns of one name, no rows.
#[test]
fn rows_and_columns() {
    let (_, file) = databases();
    execute(
        &file,
        &[
            "CREATE TABLE v (i BIGINT, r REAL, d DECIMAL(10,2), s TEXT, b BLOB, f BOOLEAN, j JSON, n)",
            "INSERT INTO v VALUES (9223372036854775807, 9e999, 10.5, '', x'0aff', TRUE, \
             '{\"a\":1,\"a\":12345678901234567890123}', NULL)",
            "INSERT INTO v VALUES (-9223372036854775808, -9e999, NULL, CAST(x'ff41' AS TEXT), \
             zeroblob(20), 0, NULL, 'NULL')",
        ],
    );
    let (code, answer) = query(&["SELECT * FROM v"]);
    assert_eq!(code, 0);
    let column = |name: &str, kind: &str| json!({"name": name, "type": kind});
    assert_eq!(
        answer,
        json!({
            "database": "MainDb",
            "kind": "SQLite",
            "columns": [
                column("i", "INTEGER"), column("r", "REAL"), column("d", "REAL"), column("s", "TEXT"),
                column("b", "BLOB"), column("f", "BOOLEAN"), column("j", "TEXT"), column("n", "TEXT"),
            ],
            "rows": [
                [i64::MAX, "Infinity", 10.5, "", "\\x0aff", 1, "{\"a\":1,\"a\":12345678901234567890123}", null],
                [i64::MIN, "-Infinity", null, "\\xff41", format!("\\x{}", "00".repeat(20)), 0, null, "NULL"],
            ],
            "more": false,
        })
    );

    let (code, out, _) = tool(&["query", "SELECT i AS a, s AS a, b, n FROM v"]);
    assert_eq!(code, 0);
    let zeros = "00".repeat(16);
    assert_eq!(
        out,
        format!(
            "MainDb: SQLite database main.db\n\
             a                    | a      | b                                              | n\n\
             9223372036854775807  | ''     | \\x0aff                                         | NULL\n\
             -9223372036854775808 | \\xff41 | \\x{zeros}… (20 bytes) | 'NULL'\n\
             2 rows\n"
        )
    );

    let (_, answer) = query(&["SELECT i, 1 + 1 FROM v WHERE 0"]);
    assert_eq!(
        answer["columns"],
        json!([column("i", "INTEGER"), column("1 + 1", "NULL")])
    );
    assert_eq!(answer["rows"], json!([]));
    let (_, out, _) = tool(&["query", "SELECT 1 AS one WHERE 0"]);
    assert_eq!(out, "MainDb: SQLite database main.db\none\n0 rows\n");
}

/// CO29: a number with a fraction keeps it in the table, and a large or small one has an exponent.
#[test]
fn floating_point_in_the_table() {
    databases();
    let (code, out, _) = tool(&[
        "query",
        "SELECT 1e-100 AS a, 1e300 AS b, 2.0 AS c, -9e999 AS d",
    ]);
    assert_eq!(code, 0);
    assert!(
        out.ends_with("a      | b     | c   | d\n1e-100 | 1e300 | 2.0 | -inf\n1 row\n"),
        "{out}"
    );
}

/// CO29: 100 rows without `--limit`, at most 1 MiB of values, and 80 characters of a value in the table.
#[test]
fn limits() {
    databases();
    let numbers = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 101) SELECT i FROM n";
    let (_, answer) = query(&[numbers]);
    assert_eq!(answer["rows"].as_array().map(Vec::len), Some(100));
    assert_eq!(answer["more"], true);
    let (_, answer) = query(&[numbers, "--limit", "101"]);
    assert_eq!(answer["rows"].as_array().map(Vec::len), Some(101));
    assert_eq!(answer["more"], false);
    let (_, out, _) = tool(&["query", numbers, "--limit", "2"]);
    assert!(
        out.ends_with("i\n1\n2\n2 rows, and there are more: --limit <n>\n"),
        "{out}"
    );

    let (_, answer) = query(&["SELECT zeroblob(700000) UNION ALL SELECT zeroblob(700000)"]);
    assert_eq!(answer["rows"].as_array().map(Vec::len), Some(1));
    let (_, out, _) = tool(&["query", "SELECT zeroblob(2000000) AS big"]);
    assert!(
        out.ends_with(
            "big\n0 rows, and there are more: the values pass 1 MiB, select less of them\n"
        ),
        "{out}"
    );
    let (_, out, _) = tool(&["query", "SELECT printf('%.200c', 'x') AS long"]);
    assert!(out.contains(&format!("\n{}…\n", "x".repeat(80))), "{out}");
}

/// CO29: nothing of a value, a name or an error of the database can send a command to a terminal.
#[test]
fn control_characters_are_escaped() {
    let (_, file) = databases();
    OPTIONS.set(Some(OrmOptions::new(url(&file))));
    let sql = "SELECT char(27, 7, 13, 10, 127, 155, 8238, 8232, 1564) AS \"n\u{1b}\u{9b}\"";
    let bad = |text: &str| {
        text.chars().any(|c| {
            (c.is_control() && c != '\n') || matches!(c, '\u{61c}' | '\u{2028}'..='\u{202e}')
        })
    };
    let (code, out, _) = tool(&["query", sql]);
    assert_eq!(code, 0);
    assert!(
        !bad(&out) && out.contains(r"\u{1b}\u{7}\r\n\u{7f}\u{9b}\u{202e}\u{2028}\u{61c}"),
        "{out:?}"
    );
    let (_, out, _) = tool(&["query", sql, "--json"]);
    assert!(
        !bad(&out) && out.contains(r"\u007f\u009b\u202e\u2028\u061c"),
        "{out:?}"
    );
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        value["rows"][0][0],
        "\u{1b}\u{7}\r\n\u{7f}\u{9b}\u{202e}\u{2028}\u{61c}"
    );

    for args in [
        &["query", "SELECT * FROM \"no\u{1b}[31m\""][..],
        &["query", "x", "--\u{1b}"],
    ] {
        let (_, out, errors) = tool(args);
        assert!(
            !bad(&out) && !bad(&errors) && errors.contains(r"\u{1b}"),
            "{errors:?}"
        );
    }
}

/// CO28: with `--write` the change is made whole, also beyond the limit of rows, and the number is that of this
/// statement.
#[test]
fn writing() {
    databases();
    let (code, out, _) = tool(&[
        "query",
        "INSERT INTO t (name) VALUES ('d'), ('e')",
        "--write",
    ]);
    assert_eq!(
        (code, out.as_str()),
        (0, "MainDb: SQLite database main.db\n2 rows changed\n")
    );
    let (code, answer) = query(&["--write", "--limit", "1", "DELETE FROM t RETURNING id"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["rows"], json!([[1]]));
    assert_eq!(
        (&answer["more"], &answer["affected"]),
        (&json!(true), &json!(5))
    );
    assert_eq!(rows("SELECT count(*) FROM t"), json!([[0]]));

    // Outside a transaction, so that `VACUUM` works.
    for sql in ["VACUUM", "CREATE TABLE u (x)", "SELECT 1"] {
        let (code, answer) = query(&["--write", sql, "--confirm", "main.db"]);
        assert_eq!(
            (code, &answer["affected"]),
            (0, &json!(0)),
            "{sql}: {answer}"
        );
    }
    let (_, out, _) = tool(&["query", "--write", "CREATE TABLE w (x)"]);
    assert!(out.ends_with("\n0 rows changed\n"), "{out}");
}

/// CO28: rows that only triggers change are said, a constraint says what `OR FAIL` leaves, and a locked database is
/// an error that does not offer `--write`.
#[test]
fn what_writing_says() {
    let (_, file) = databases();
    execute(
        &file,
        &[
            "CREATE VIEW names AS SELECT name FROM t",
            "CREATE TRIGGER add_name INSTEAD OF INSERT ON names BEGIN INSERT INTO t (name) VALUES (new.name); END",
        ],
    );
    let (code, out, _) = tool(&["query", "INSERT INTO names VALUES ('d')", "--write"]);
    assert_eq!(code, 0);
    assert!(
        out.ends_with("\n0 rows changed\nits triggers changed rows\n"),
        "{out}"
    );
    let (_, answer) = query(&["--write", "INSERT INTO names VALUES ('e')"]);
    assert_eq!(
        (&answer["affected"], &answer["by_triggers"]),
        (&json!(0), &json!(true))
    );

    let (code, answer) = query(&[
        "--write",
        "INSERT OR FAIL INTO t (name) VALUES ('f'), ('a')",
    ]);
    assert_eq!(code, 1);
    let error = answer["error"].as_str().unwrap();
    assert!(
        error.ends_with("\nwith `OR FAIL`, the rows changed before the error stay"),
        "{error}"
    );
    assert_eq!(
        rows("SELECT count(*) FROM t WHERE name = 'f'"),
        json!([[1]])
    );

    // The busy timeout of the application holds with `--write`; reading has that of sqlx, which is 5 seconds.
    OPTIONS.set(Some(OrmOptions::new(url(&file)).connect_options(
        |connect| {
            connect.map_sqlx_sqlite_opts(|sqlite| {
                sqlite.busy_timeout(std::time::Duration::from_millis(50))
            });
        },
    )));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let app = runtime.block_on(application(&file, false));
    runtime
        .block_on(app.execute_unprepared("BEGIN EXCLUSIVE"))
        .unwrap();
    let (code, answer) = query(&["--write", "DELETE FROM t"]);
    assert_eq!(code, 1);
    let error = answer["error"].as_str().unwrap();
    assert!(
        error.contains("database is locked") && !error.contains("--write"),
        "{error}"
    );
    runtime
        .block_on(app.execute_unprepared("ROLLBACK"))
        .unwrap();
    runtime.block_on(app.close()).unwrap();
}

/// What `--write` does not take: a script, a trigger, another database than the one that `--confirm` names.
#[test]
fn writing_refused() {
    let (folder, _) = databases();
    let before = files(&folder);
    for args in [
        &["DELETE FROM t; COMMIT"][..],
        &["CREATE TRIGGER g AFTER DELETE ON t BEGIN SELECT 1; END"],
        &["DELETE FROM t WHERE id = ?"],
        &["DELETE FROM t", "--confirm", "other.db"],
    ] {
        let (code, answer) = query(&[&["--write"], args].concat());
        assert_eq!(code, 1, "{args:?}: {answer}");
        assert!(files(&folder) == before, "{args:?}");
    }
    let (_, answer) = query(&["DELETE FROM t"]);
    let error = answer["error"].as_str().unwrap();
    assert!(
        error.ends_with("\nthis only reads. To change something, add --write"),
        "{error}"
    );
}

/// An argument that is not exactly understood runs nothing, and its text is not repeated.
#[test]
fn wrong_arguments_run_nothing() {
    let (folder, _) = databases();
    let before = files(&folder);
    let delete = "DELETE FROM t";
    for args in [
        &["query"][..],
        &["query", "--write"],
        &["query", delete, "--wrtie"],
        &["query", delete, "--write", "--write"],
        &["query", delete, "--write", "--limit", "1", "--limit", "2"],
        &[
            "query",
            delete,
            "--write",
            "--confirm",
            "main.db",
            "--confirm",
            "main.db",
        ],
        &["query", "--write", "--file", "a.sql", "--file", "b.sql"],
        &[
            "query",
            delete,
            "--write",
            "--database",
            "MainDb",
            "--database",
            "MainDb",
        ],
        &["query", delete, "--write=true"],
        &["query", delete, "--write", "--limit"],
        &["query", delete, "--write", "--limit", "0"],
        &["query", delete, "--write", "--limit", "-1"],
        &["query", delete, "--write", "--limit", "many"],
        &["query", delete, "--write", "--confirm"],
        &["query", delete, "--confirm", "main.db"],
        &["query", delete, "--write", "-"],
        &["query", delete, "--write", "--file", "x.sql"],
        &["query", delete, "--write", "--database"],
        &["query", delete, "--write", "password = 'hunter2'"],
        &["query", "--write", "DELETE", "FROM", "t"],
        &["query", "--write", "--password = 'hunter2'"],
        &["migration:run", "--write"],
        &["migration:show", "--limit", "1"],
        &["migration:show", "-"],
        &["--write", delete],
    ] {
        let (code, out, errors) = tool(args);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}: {errors}");
        assert!(!errors.contains("hunter2"), "{errors}");
        assert!(files(&folder) == before, "{args:?}");
    }
    let (code, out, _) = tool(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.contains("never an instruction"), "{out}");
}

/// CO25: the statement from a file, in the encodings that are written on Windows.
#[test]
fn from_a_file() {
    let (folder, _) = databases();
    let file = folder.with_extension("sql");
    let sql = "SELECT 'é \"q\" $x % `y`'\n, count(*) FROM t";
    let utf16: Vec<u8> = std::iter::once(0xfeff)
        .chain(sql.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let marked = format!("\u{feff}{sql}");
    for bytes in [sql.as_bytes(), &utf16, marked.as_bytes()] {
        std::fs::write(&file, bytes).unwrap();
        let (code, answer) = query(&["--file", &slashes(&file)]);
        assert_eq!(code, 0, "{answer}");
        assert_eq!(answer["rows"], json!([["é \"q\" $x % `y`", 3]]));
    }
    for bytes in [&b""[..], b" \n", &[0x80]] {
        std::fs::write(&file, bytes).unwrap();
        assert_eq!(query(&["--file", &slashes(&file)]).0, 1, "{bytes:?}");
    }
    std::fs::remove_file(&file).unwrap();
    assert_eq!(query(&["--file", &slashes(&file)]).0, 1);
}

/// The other half of [`from_the_standard_input`], in a process of its own, whose standard input is the statement.
#[test]
#[ignore = "run by from_the_standard_input"]
fn child_that_reads_the_input() {
    databases();
    let (code, out, errors) = tool(&["query", "-", "--json"]);
    println!("answer {code} {out}{errors}");
}

/// CO25: `-` takes the statement from the standard input.
#[test]
fn from_the_standard_input() {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "child_that_reads_the_input",
            "--ignored",
            "--nocapture",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let sql = "SELECT name, 'é' FROM t\nWHERE id = 2";
    child
        .stdin
        .take()
        .unwrap()
        .write_all(sql.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let out = String::from_utf8(output.stdout).unwrap();
    assert!(
        out.contains("answer 0 {") && out.contains("[[\"b\",\"é\"]]"),
        "{out}"
    );
}

/// A file that does not exist is not created, and a database in memory is refused.
#[test]
fn missing_and_in_memory() {
    let folder = folder();
    for text in [
        url(&folder.join("no.db")),
        format!("sqlite://{}", slashes(&folder.join("no.db"))),
        format!("sqlite:file:{}%3Fmode=rwc", slashes(&folder.join("no.db"))),
    ] {
        OPTIONS.set(Some(OrmOptions::new(text.clone())));
        for args in [&["SELECT 1"][..], &["--write", "CREATE TABLE u (x)"]] {
            let (code, answer) = query(args);
            assert_eq!(code, 1, "{text}");
            let error = answer["error"].as_str().unwrap();
            assert!(error.contains("`query` never creates it"), "{error}");
            // Nothing of the URL is printed but the file and its folder.
            assert!(
                !error.contains("sqlite:") && !error.contains("mode="),
                "{error}"
            );
            assert!(files(&folder).is_empty(), "{text}");
        }
    }
    OPTIONS.set(Some(OrmOptions::new("sqlite::memory:")));
    let (code, answer) = query(&["SELECT 1"]);
    assert_eq!(code, 1);
    assert!(
        answer["error"].as_str().unwrap().contains("in memory"),
        "{answer}"
    );
}

/// A database in WAL mode, with the application running and stopped: what is committed is read, and the file of the
/// database and its log keep their bytes. SQLite may make `-shm` and an empty `-wal`.
#[test]
fn a_database_in_wal_mode() {
    let folder = folder();
    let file = folder.join("main.db");
    OPTIONS.set(Some(OrmOptions::new(url(&file))));
    let data = |folder: &Path| {
        let mut files = files_without(folder, "main.db-shm");
        files.retain(|_, bytes| !bytes.is_empty());
        files
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let app = runtime.block_on(application(&file, true));
    runtime
        .block_on(app.execute_unprepared("CREATE TABLE t (x); INSERT INTO t VALUES (1)"))
        .unwrap();
    let before = data(&folder);
    assert!(before.contains_key("main.db-wal"));
    assert_eq!(rows("SELECT x FROM t"), json!([[1]]));
    for sql in [
        "PRAGMA wal_checkpoint(TRUNCATE)",
        "PRAGMA journal_mode = DELETE",
        "DELETE FROM t",
    ] {
        query(&[sql]);
        assert!(data(&folder) == before, "{sql}");
    }
    // The application goes on.
    runtime
        .block_on(app.execute_unprepared("INSERT INTO t VALUES (2)"))
        .unwrap();
    runtime.block_on(app.close()).unwrap();

    let before = data(&folder);
    assert_eq!(rows("SELECT x FROM t"), json!([[1], [2]]));
    query(&["PRAGMA wal_checkpoint(TRUNCATE)"]);
    assert!(data(&folder) == before);
    execute(&file, &["INSERT INTO t VALUES (3)"]);
    assert_eq!(rows("SELECT count(*) FROM t"), json!([[3]]));
}

/// Returns the files of a folder but one, which a connection may hold locked in parts.
fn files_without(folder: &Path, skipped: &str) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_name() != skipped)
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(entry.path()).unwrap())
        })
        .collect()
}

/// A journal that a killed application left is not rolled back by a query, which would write. The message says what
/// to do.
#[test]
fn a_journal_that_was_left() {
    let source = folder();
    let file = source.join("main.db");
    let killed = folder();
    block_on(async {
        let app = application(&file, false).await;
        for sql in [
            "CREATE TABLE t (x)",
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000) \
             INSERT INTO t SELECT hex(randomblob(100)) FROM n",
            "PRAGMA cache_size = 1",
            "BEGIN",
            "UPDATE t SET x = 'y'",
        ] {
            app.execute_unprepared(sql).await.unwrap();
        }
        // The files as a kill would leave them.
        for name in ["main.db", "main.db-journal"] {
            std::fs::copy(source.join(name), killed.join(name)).unwrap();
        }
        app.execute_unprepared("ROLLBACK").await.unwrap();
        app.close().await.unwrap();
    });
    OPTIONS.set(Some(OrmOptions::new(url(&killed.join("main.db")))));
    let before = files(&killed);
    let (code, answer) = query(&["SELECT count(*) FROM t"]);
    assert_eq!(code, 1);
    let error = answer["error"].as_str().unwrap();
    assert!(
        error.contains("start the application once") && !error.contains("--write"),
        "{error}"
    );
    assert!(files(&killed) == before);
}

/// Nothing is sent to PostgreSQL or MySQL, with and without `--write`: the port is closed, and the answer is not that
/// of a failed connection.
#[cfg(any(feature = "postgres", feature = "mysql"))]
#[test]
fn servers_are_refused() {
    let urls = [
        #[cfg(feature = "postgres")]
        ("PostgreSQL", "postgres://ada:hunter2@127.0.0.1:1/shop"),
        #[cfg(feature = "mysql")]
        ("MySQL", "mysql://ada:hunter2@127.0.0.1:1/shop"),
    ];
    for (kind, text) in urls {
        OPTIONS.set(Some(OrmOptions::new(text)));
        for args in [&["SELECT 1"][..], &["--write", "DELETE FROM t"]] {
            let (code, answer) = query(args);
            assert_eq!(code, 1);
            assert_eq!(
                answer["error"],
                format!(
                    "`query` is for SQLite only so far: use the client of {kind} for this database"
                )
            );
        }
    }
}
