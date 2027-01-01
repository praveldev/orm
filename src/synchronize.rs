//! Runs the `sync` of SeaORM, and sends some of its statements differently: a database refuses two of them, and two
//! lose a unique key.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, DbErr, ExecResult, QueryResult, Statement,
    entity::prelude::async_trait,
    sea_query::{Alias, Index, SelectStatement},
};
use sea_schema::sqlx_types::{SqlxError, SqlxRow};

use crate::{entities::Entities, options::Register};

/// Returns the entities that `register` lists for a database of the kind of `connection`.
pub(crate) fn entities(connection: &DatabaseConnection, register: &Register) -> Entities {
    register(Entities::new(connection.get_database_backend()))
}

/// Creates what the tables of the entities of `register` lack, as at the start of the application, and as
/// `schema:sync` does. Without `drops_allowed` a statement that drops is an error. Fails with the error of the first
/// statement that does; those before it stay. Returns also the statements that ran.
pub(crate) async fn synchronize(
    connection: &DatabaseConnection,
    register: &Register,
    drops_allowed: bool,
) -> (Vec<String>, Result<(), DbErr>) {
    let synchronized = Synchronized {
        drops_allowed,
        ..Synchronized::new(connection)
    };
    let builder = || entities(connection, register).into_builder();
    let mut result = builder().sync(&synchronized).await;
    // `sync` compares with the tables from before a rename, so it leaves a renamed column without its unique key.
    if result.is_ok() && synchronized.renamed.load(Ordering::Relaxed) {
        result = builder().sync(&synchronized).await;
    }
    (synchronized.into_statements(), result)
}

/// Returns the statements that [`synchronize`] would send now, in order, and changes nothing. After a renamed column,
/// `synchronize` reads the tables again and may send more. Fails when the database cannot be read.
#[cfg(feature = "migrations")]
pub(crate) async fn plan(
    connection: &DatabaseConnection,
    register: &Register,
) -> Result<Vec<String>, DbErr> {
    let synchronized = Synchronized {
        is_listing: true,
        ..Synchronized::new(connection)
    };
    entities(connection, register)
        .into_builder()
        .sync(&synchronized)
        .await?;
    Ok(synchronized.into_statements())
}

/// Tells whether a statement of [`synchronize`] drops something. A name that holds the word counts too: the safe side.
pub(crate) fn drops(statement: &str) -> bool {
    statement.to_ascii_uppercase().contains("DROP ")
}

/// The connection that `sync` gets: it passes everything on, except the statements of [`recognize`].
struct Synchronized<'c> {
    connection: &'c DatabaseConnection,
    /// Whether a column was renamed.
    renamed: AtomicBool,
    /// The statements that ran, or, with `is_listing`, those that would be sent.
    statements: Mutex<Vec<String>>,
    /// Whether the statements are only listed and not sent.
    is_listing: bool,
    /// Whether a statement that drops may be sent.
    drops_allowed: bool,
}

impl<'c> Synchronized<'c> {
    /// Wraps `connection`.
    fn new(connection: &'c DatabaseConnection) -> Self {
        Self {
            connection,
            renamed: AtomicBool::new(false),
            statements: Mutex::default(),
            is_listing: false,
            drops_allowed: true,
        }
    }

    /// Executes `sql`, which has no values. Fails when the database does.
    async fn send(&self, sql: String) -> Result<ExecResult, DbErr> {
        let backend = self.connection.get_database_backend();
        self.emit(Statement::from_string(backend, sql)).await
    }

    /// Executes a statement of `sync`, or only lists it. Fails when the database does, and for a drop that is not
    /// allowed, before it is sent.
    async fn emit(&self, statement: Statement) -> Result<ExecResult, DbErr> {
        if self.is_listing {
            self.note(statement.sql);
            // `sync` wants a result.
            return self.connection.execute_unprepared("SELECT 1").await;
        }
        if !self.drops_allowed && drops(&statement.sql) {
            return Err(DbErr::Custom(format!(
                "schema sync: not sent, since it drops and that was not allowed: {}",
                statement.sql
            )));
        }
        let sql = statement.sql.clone();
        let result = self.connection.execute_raw(statement).await?;
        self.note(sql);
        Ok(result)
    }

    /// Adds a statement to the list.
    fn note(&self, sql: String) {
        self.statements
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(sql);
    }

    /// Returns the list.
    fn into_statements(self) -> Vec<String> {
        let statements = self.statements.into_inner();
        statements.unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a column to a table of SQLite without its `UNIQUE`, which SQLite refuses there, and then the unique index
    /// that `sync` looks for. Fails when the name of the index is taken, before the column is added, and when the
    /// database does.
    async fn add_unique(
        &self,
        add: String,
        index: String,
        name: &str,
    ) -> Result<ExecResult, DbErr> {
        let taken = Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ? COLLATE NOCASE",
            [name.into()],
        );
        if self.connection.query_one_raw(taken).await?.is_some() {
            return Err(DbErr::Custom(format!(
                "schema sync: the index `{name}` of a new unique column exists already; rename the group \
                 `unique = \"..\"` that has this name, or drop the index"
            )));
        }
        self.send(add).await?;
        self.send(index).await
    }

    /// Drops a unique key of a table of PostgreSQL, which `sync` takes for a constraint: that of a `unique_key` is an
    /// index without one. `table` and `name` are quoted, `sql` is the statement of `sync`. Fails when the database does.
    async fn drop_constraint(
        &self,
        table: &str,
        name: &str,
        sql: String,
    ) -> Result<ExecResult, DbErr> {
        // Only an index of this table: the same name in another schema of the search path is left alone.
        let index = Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT n.nspname AS schema, EXISTS (SELECT 1 FROM pg_constraint k WHERE k.conrelid = i.indrelid \
             AND k.conindid = i.indexrelid AND k.contype = 'u') AS constrained FROM pg_index i \
             JOIN pg_class c ON c.oid = i.indexrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE i.indrelid = $1::text::regclass AND c.relname = $2",
            [table.into(), unquoted(name).into()],
        );
        match self.connection.query_one_raw(index).await? {
            Some(row) if !row.try_get::<bool>("", "constrained")? => {
                let schema: String = row.try_get("", "schema")?;
                let schema = schema.replace('"', "\"\"");
                self.send(format!("DROP INDEX IF EXISTS \"{schema}\".{name}"))
                    .await
            }
            Some(_) => self.send(sql).await,
            // Another node dropped it since `sync` read the table.
            None => {
                self.send(format!(
                    "ALTER TABLE {table} DROP CONSTRAINT IF EXISTS {name}"
                ))
                .await
            }
        }
    }
}

impl Synchronized<'_> {
    /// Logs that a unique key goes: `sync` sends such a statement only for one that no entity declares. Nothing goes
    /// when the statements are only listed, or the drop is refused.
    fn warn_of_drop(&self, name: &str) {
        if !self.is_listing && self.drops_allowed {
            tracing::warn!("schema sync: drops the unique key {name}, which no entity declares");
        }
    }
}

#[async_trait::async_trait]
impl ConnectionTrait for Synchronized<'_> {
    /// Returns that of the connection.
    fn get_database_backend(&self) -> DbBackend {
        self.connection.get_database_backend()
    }

    /// Executes `statement`, or what takes its place. Fails when the database does.
    async fn execute_raw(&self, statement: Statement) -> Result<ExecResult, DbErr> {
        match recognize(statement.db_backend, &statement.sql) {
            Change::UniqueColumn { add, index, name } => {
                return self.add_unique(add, index, &name).await;
            }
            Change::DropConstraint { table, name } => {
                self.warn_of_drop(&name);
                return self.drop_constraint(&table, &name, statement.sql).await;
            }
            Change::DropIndex(name) => self.warn_of_drop(&name),
            Change::Rename => self.renamed.store(true, Ordering::Relaxed),
            Change::Other => {}
        }
        self.emit(statement).await
    }

    /// Passes the text on, as [`execute_raw`](Self::execute_raw) does. Fails when the database does.
    async fn execute_unprepared(&self, sql: &str) -> Result<ExecResult, DbErr> {
        self.send(sql.to_owned()).await
    }

    /// Passes the statement on. Fails when the database does.
    async fn query_one_raw(&self, statement: Statement) -> Result<Option<QueryResult>, DbErr> {
        self.connection.query_one_raw(statement).await
    }

    /// Passes the statement on. Fails when the database does.
    async fn query_all_raw(&self, statement: Statement) -> Result<Vec<QueryResult>, DbErr> {
        self.connection.query_all_raw(statement).await
    }
}

#[async_trait::async_trait]
impl sea_schema::Connection for Synchronized<'_> {
    /// Reads the schema through the connection. Fails when the database does.
    async fn query_all(&self, select: SelectStatement) -> Result<Vec<SqlxRow>, SqlxError> {
        sea_schema::Connection::query_all(self.connection, select).await
    }

    /// Reads the schema through the connection. Fails when the database does.
    async fn query_all_raw(&self, sql: String) -> Result<Vec<SqlxRow>, SqlxError> {
        sea_schema::Connection::query_all_raw(self.connection, sql).await
    }
}

/// A statement of `sync` that is not passed on as it is, or not only.
#[derive(Debug, PartialEq)]
enum Change {
    /// SQLite, `ADD COLUMN .. UNIQUE`: the statement without `UNIQUE`, the unique index and its name.
    UniqueColumn {
        add: String,
        index: String,
        name: String,
    },
    /// PostgreSQL, `DROP CONSTRAINT`: the table and the name, quoted.
    DropConstraint { table: String, name: String },
    /// `DROP INDEX`: the name as it is written.
    DropIndex(String),
    /// `RENAME COLUMN`.
    Rename,
    /// Anything else.
    Other,
}

/// Says what `sql` is.
fn recognize(backend: DbBackend, sql: &str) -> Change {
    let tokens = tokens(sql);
    let words: Vec<&str> = tokens.iter().map(|(_, token)| *token).collect();
    match (backend, words.as_slice()) {
        (DbBackend::Sqlite, ["ALTER", "TABLE", table, "ADD", "COLUMN", column, ..]) => {
            unique_column(sql, &tokens, table, column).unwrap_or(Change::Other)
        }
        (DbBackend::Postgres, ["ALTER", "TABLE", table @ .., "DROP", "CONSTRAINT", name]) => {
            Change::DropConstraint {
                table: table.concat(),
                name: (*name).to_owned(),
            }
        }
        (_, ["DROP", "INDEX", name, ..]) => Change::DropIndex((*name).to_owned()),
        (_, ["ALTER", "TABLE", rest @ ..])
            if rest.windows(2).any(|w| w == ["RENAME", "COLUMN"]) =>
        {
            Change::Rename
        }
        _ => Change::Other,
    }
}

/// Returns the change of an `ADD COLUMN` of SQLite that says `UNIQUE`, or `None`.
fn unique_column(sql: &str, tokens: &[(usize, &str)], table: &str, column: &str) -> Option<Change> {
    let mut depth = 0_u32;
    let (unique, _) = tokens.iter().find(|(_, token)| {
        match *token {
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && *token == "UNIQUE"
    })?;
    let add = [sql.get(..*unique)?, sql.get(unique + "UNIQUE".len()..)?].concat();
    let (table, column) = (unquoted(table), unquoted(column));
    let name = format!("idx-{table}-{column}");
    // Not `IF NOT EXISTS`: an index of that name on other columns would leave this one not unique.
    let index = Index::create()
        // sea-query writes the name of an index between quotes without doubling those inside it.
        .name(name.replace('"', "\"\""))
        .table(Alias::new(table))
        .col(Alias::new(column))
        .unique()
        .to_owned();
    let index = DbBackend::Sqlite.build(&index).sql;
    Some(Change::UniqueColumn { add, index, name })
}

/// Splits `sql` into words, quoted names and texts with their quotes, and `(`, `)`, `.` and `,`, each with the byte
/// at which it starts.
fn tokens(sql: &str) -> Vec<(usize, &str)> {
    let mut tokens = Vec::new();
    let mut rest = sql.trim_start();
    while let Some(first) = rest.chars().next() {
        let end = match first {
            // A doubled quote reads as two quoted parts side by side, which the loop below joins.
            '"' | '\'' => {
                let mut end = 0;
                while let Some(part) = rest.get(end..).and_then(|part| part.strip_prefix(first)) {
                    end = part
                        .find(first)
                        .map_or(rest.len(), |at| rest.len() - part.len() + at + 1);
                }
                end
            }
            '(' | ')' | '.' | ',' => 1,
            _ => rest
                .find(|next: char| next.is_whitespace() || "\"'().,".contains(next))
                .unwrap_or(rest.len()),
        };
        let Some((token, tail)) = rest.split_at_checked(end) else {
            break;
        };
        tokens.push((sql.len() - rest.len(), token));
        rest = tail.trim_start();
    }
    tokens
}

/// Returns the name inside `"..."`, or `token` itself when it has no quotes.
fn unquoted(token: &str) -> String {
    token
        .strip_prefix('"')
        .and_then(|token| token.strip_suffix('"'))
        .map_or_else(|| token.to_owned(), |name| name.replace("\"\"", "\""))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sea_orm::{
        MockDatabase, MockExecResult, Value,
        sea_query::{ColumnDef, Table, TableAlterStatement},
    };

    use super::*;

    /// CO32: every statement that drops counts, in any case; a name that only looks like one does too.
    #[test]
    fn what_drops() {
        for statement in [
            "DROP INDEX \"mine\"",
            "drop index if exists \"mine\"",
            "ALTER TABLE \"a\" DROP CONSTRAINT \"b\"",
            "CREATE TABLE \"a drop b\" ()",
        ] {
            assert!(drops(statement), "{statement}");
        }
        for statement in [
            "CREATE TABLE \"drops\" ()",
            "ALTER TABLE \"a\" RENAME COLUMN \"b\" TO \"c\"",
        ] {
            assert!(!drops(statement), "{statement}");
        }
    }

    /// Returns what reaches a mock of `backend` when `sync` executes `statement`, and the mock answers its queries
    /// with `rows`.
    async fn sent(
        backend: DbBackend,
        statement: &TableAlterStatement,
        rows: Vec<Vec<BTreeMap<&'static str, Value>>>,
    ) -> Vec<String> {
        let result = MockExecResult {
            last_insert_id: 0,
            rows_affected: 0,
        };
        let connection = MockDatabase::new(backend)
            .append_query_results(rows)
            .append_exec_results([result.clone(), result])
            .into_connection();
        Synchronized::new(&connection)
            .execute(statement)
            .await
            .unwrap();
        connection
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(|statement| statement.sql.clone())
            .collect()
    }

    /// The answer of the query about the index of a key.
    fn index_of(schema: &str, constrained: bool) -> Vec<BTreeMap<&'static str, Value>> {
        vec![BTreeMap::from([
            ("schema", schema.into()),
            ("constrained", constrained.into()),
        ])]
    }

    /// A constraint is dropped as `sync` says; an index without one, in the schema where it is.
    #[tokio::test]
    async fn postgres_drops_a_constraint_or_an_index() {
        let drop = Table::alter()
            .table((Alias::new("my schema"), Alias::new("people")))
            .drop_constraint(Alias::new("idx \"b\" . UNIQUE"))
            .to_owned();
        let original = DbBackend::Postgres.build(&drop).sql;
        let constraint = sent(
            DbBackend::Postgres,
            &drop,
            vec![index_of("my schema", true)],
        )
        .await;
        assert_eq!(constraint.last(), Some(&original));

        let index = sent(
            DbBackend::Postgres,
            &drop,
            vec![index_of("my \"own\" schema", false)],
        )
        .await;
        assert_eq!(index.len(), 2);
        assert_eq!(
            index.last().unwrap(),
            "DROP INDEX IF EXISTS \"my \"\"own\"\" schema\".\"idx \"\"b\"\" . UNIQUE\""
        );

        let gone = sent(DbBackend::Postgres, &drop, vec![Vec::new()]).await;
        assert_eq!(
            gone.last().unwrap(),
            "ALTER TABLE \"my schema\".\"people\" DROP CONSTRAINT IF EXISTS \"idx \"\"b\"\" . UNIQUE\""
        );
    }

    /// Only the keyword `UNIQUE` is taken out, not the word in a name or a default.
    #[tokio::test]
    async fn sqlite_takes_out_the_keyword_only() {
        let column = ColumnDef::new(Alias::new("a \"UNIQUE\" one"))
            .string()
            .default("it's UNIQUE (")
            .unique_key()
            .to_owned();
        let add = Table::alter()
            .table(Alias::new("UNIQUE people"))
            .add_column(column)
            .to_owned();
        assert_eq!(
            sent(DbBackend::Sqlite, &add, vec![Vec::new()])
                .await
                .split_off(1),
            [
                "ALTER TABLE \"UNIQUE people\" ADD COLUMN \"a \"\"UNIQUE\"\" one\" varchar DEFAULT \
                 'it''s UNIQUE (' ",
                "CREATE UNIQUE INDEX \"idx-UNIQUE people-a \"\"UNIQUE\"\" one\" ON \"UNIQUE people\" \
                 (\"a \"\"UNIQUE\"\" one\")"
            ]
        );
    }

    /// Other databases and other statements get what `sync` built.
    #[tokio::test]
    async fn other_statements_pass_unchanged() {
        let add = Table::alter()
            .table(Alias::new("people"))
            .add_column(ColumnDef::new(Alias::new("mail")).string().unique_key())
            .to_owned();
        for backend in [DbBackend::MySql, DbBackend::Postgres] {
            assert_eq!(
                sent(backend, &add, Vec::new()).await,
                [backend.build(&add).sql]
            );
        }
        let rename = "ALTER TABLE \"people\" RENAME COLUMN \"UNIQUE\" TO \"b\"";
        assert_eq!(recognize(DbBackend::Sqlite, rename), Change::Rename);
        let other = "ALTER TABLE \"people\" ADD COLUMN \"RENAME COLUMN\" text";
        assert_eq!(recognize(DbBackend::Sqlite, other), Change::Other);
        assert_eq!(
            recognize(DbBackend::MySql, "DROP INDEX `k` ON `people`"),
            Change::DropIndex("`k`".to_owned())
        );
    }
}
