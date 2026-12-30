//! Compares the entities with the tables of a database, and writes what the tables lack. It adds and renames; it never
//! drops and never changes a type: those are named and left to the user.

use std::collections::{BTreeMap, BTreeSet};

use sea_orm::{
    DatabaseConnection, DbBackend, DbErr,
    sea_query::{
        Alias, ColumnDef, ColumnSpec, ColumnType, Expr, ForeignKey, Index, IndexCreateStatement,
        Keyword, StringLen, Table, TableRef,
    },
};

use crate::entities::{Entities, Listed};

/// What the entities have and the database lacks, and what differs otherwise.
#[derive(Debug, Default)]
pub(crate) struct Changes {
    /// The statements that add it.
    pub up: Vec<String>,
    /// The statements that take it back, in the order to run them.
    pub down: Vec<String>,
    /// What is not written.
    pub left_out: Vec<LeftOut>,
}

/// A difference that needs a decision of the user.
#[derive(Debug)]
pub(crate) struct LeftOut {
    /// The table.
    pub table: String,
    /// The column or index, when it is not about the whole table.
    pub name: Option<String>,
    /// What differs and what to do.
    pub reason: String,
    /// Whether `--check` fails for it. Not for a table without an entity.
    pub is_counted: bool,
    /// Whether the tables lack something that the entities need, so that `schema:sync` is not done.
    pub is_lacking: bool,
}

/// A table as the database has it.
#[derive(Default)]
struct Found {
    columns: Vec<FoundColumn>,
    /// The indexes and unique keys without the primary key. PostgreSQL gives unique constraints only.
    indexes: Vec<FoundIndex>,
    keys: Vec<FoundKey>,
    /// The columns of the primary key.
    primary: Vec<String>,
}

/// A column of the database.
struct FoundColumn {
    name: String,
    kind: ColumnType,
    not_null: bool,
}

/// An index or unique key of the database.
struct FoundIndex {
    name: String,
    columns: Vec<String>,
    unique: bool,
    /// Whether it has a `WHERE`.
    partial: bool,
}

/// A foreign key of the database.
struct FoundKey {
    /// Empty on SQLite, which has no names for foreign keys.
    name: String,
    columns: Vec<String>,
    table: String,
    references: Vec<String>,
    /// What `ON DELETE` does, as [`action`] writes it.
    on_delete: String,
    on_update: String,
}

/// What was read from the database.
#[derive(Default)]
struct Read {
    tables: Vec<(String, Found)>,
    /// The `CREATE TYPE` of each enum of PostgreSQL.
    enums: Vec<String>,
    /// The schema of PostgreSQL that was read.
    schema: Option<String>,
}

/// A statement and the one that takes it back.
type Step = (String, String);

/// The statements in the order of their kinds: a later kind may need an earlier one.
#[derive(Default)]
struct Steps {
    renames: Vec<Step>,
    types: Vec<Step>,
    tables: Vec<Step>,
    columns: Vec<Step>,
    indexes: Vec<Step>,
    keys: Vec<Step>,
}

/// Compares the entities with the tables of the database and changes nothing. `ignored` is the table of the
/// migrations. Fails when the database cannot be read, and for MySQL, for which this was never run.
pub(crate) async fn compare(
    db: &DatabaseConnection,
    entities: &Entities,
    ignored: &str,
) -> Result<Changes, DbErr> {
    let backend = db.get_database_backend();
    let read = read(db).await?;
    let same = |a: &str, b: &str| {
        // SQLite does not tell names apart by their case.
        a == b || (backend == DbBackend::Sqlite && a.eq_ignore_ascii_case(b))
    };
    let find = |name: &str| read.tables.iter().find(|(table, _)| same(table, name));
    let mut steps = Steps::default();
    let mut left = Vec::new();
    let mut new = Vec::new();
    let mut existing = Vec::new();
    for entity in entities.listed() {
        let name = table_name(entity);
        if let Some(schema) = &entity.schema
            && read.schema.as_ref() != Some(schema)
            && backend != DbBackend::Sqlite
        {
            let reason = format!(
                "it is in the schema `{schema}`, which is not compared: write its migration yourself"
            );
            left.push(lack(&name, None, reason));
            continue;
        }
        enums(backend, entity, &read.enums, &name, &mut steps, &mut left);
        match find(&name) {
            None => new.push(entity),
            Some((_, found)) => existing.push((entity, name, found)),
        }
    }
    let exists = |name: &str| find(name).is_some();
    let written = new_tables(backend, new, &exists, &mut steps, &mut left);
    // What a foreign key may refer to.
    let available: Vec<String> = read
        .tables
        .iter()
        .map(|(table, _)| table.clone())
        .chain(written)
        .collect();
    // The renames of every table: a key refers to a column of another one.
    let renames: BTreeMap<String, BTreeMap<String, String>> = existing
        .iter()
        .map(|(entity, name, found)| (name.clone(), renames(backend, entity, found)))
        .collect();
    for (entity, name, found) in existing {
        let mut table = Existing {
            backend,
            entity,
            renamed: renames.get(&name).cloned().unwrap_or_default(),
            name,
            found,
            available: &available,
            skipped: BTreeSet::new(),
        };
        table.columns(&mut steps, &mut left);
        table.indexes(db, &mut steps, &mut left).await?;
        table.keys(&renames, &mut steps, &mut left);
    }
    for (table, _) in &read.tables {
        let listed = entities
            .listed()
            .iter()
            .any(|entity| same(table, &table_name(entity)));
        if !listed && !same(table, ignored) {
            left.push(LeftOut {
                table: table.clone(),
                name: None,
                reason: "no listed entity has this table: it is kept. List the entity with `.entities(..)` when it has \
                         one"
                    .to_owned(),
                is_counted: false,
                is_lacking: false,
            });
        }
    }
    let all = [
        steps.renames,
        steps.types,
        steps.tables,
        steps.columns,
        steps.indexes,
        steps.keys,
    ]
    .concat();
    let (up, mut down): (Vec<String>, Vec<String>) = all.into_iter().unzip();
    down.reverse();
    Ok(Changes {
        up,
        down,
        left_out: left,
    })
}

/// Looks up an index of a table of the current schema of PostgreSQL by its name: `None` when there is none, else
/// whether it is a unique key over all rows. Fails when the database does.
async fn index_of_postgres(
    db: &DatabaseConnection,
    table: &str,
    name: &str,
) -> Result<Option<bool>, DbErr> {
    use sea_orm::ConnectionTrait as _;

    let sql = "SELECT i.indisunique AND i.indpred IS NULL FROM pg_index i \
               JOIN pg_class c ON c.oid = i.indexrelid JOIN pg_class t ON t.oid = i.indrelid \
               JOIN pg_namespace n ON n.oid = t.relnamespace \
               WHERE n.nspname = CURRENT_SCHEMA() AND t.relname = $1 AND c.relname = $2";
    let statement = sea_orm::Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        [table.into(), name.into()],
    );
    let row = db.query_one_raw(statement).await?;
    row.map(|row| row.try_get_by_index(0)).transpose()
}

/// Returns the default of a column, when it is not `NULL`.
fn given_default(spec: &ColumnSpec) -> Option<&Expr> {
    spec.default
        .as_ref()
        .filter(|default| !matches!(default, Expr::Keyword(Keyword::Null)))
}

/// Returns a difference that counts.
fn leave(table: &str, name: Option<&str>, reason: impl Into<String>) -> LeftOut {
    LeftOut {
        table: table.to_owned(),
        name: name.map(str::to_owned),
        reason: reason.into(),
        is_counted: true,
        is_lacking: false,
    }
}

/// Returns a difference that counts, of something that the tables lack.
fn lack(table: &str, name: Option<&str>, reason: impl Into<String>) -> LeftOut {
    LeftOut {
        is_lacking: true,
        ..leave(table, name, reason)
    }
}

/// Returns a name as the database stores it: PostgreSQL cuts it to 63 bytes, at the end of a character.
fn stored(backend: DbBackend, name: &str) -> &str {
    if backend != DbBackend::Postgres {
        return name;
    }
    let mut end = name.len().min(63);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.get(..end).unwrap_or(name)
}

/// Returns what a foreign key does on a change of the row it refers to, by the name of the variant, which the types of
/// `sea-query` and `sea-schema` share. Nothing said is `NoAction`.
fn action(action: Option<impl std::fmt::Debug>) -> String {
    action.map_or_else(|| "NoAction".to_owned(), |action| format!("{action:?}"))
}

/// Returns the columns of a table that the entity renames with `renamed_from`, from the old name to the new one.
fn renames(backend: DbBackend, entity: &Listed, found: &Found) -> BTreeMap<String, String> {
    let same =
        |a: &str, b: &str| a == b || (backend == DbBackend::Sqlite && a.eq_ignore_ascii_case(b));
    let columns = entity.table.get_columns();
    let has_field = |name: &str| columns.iter().any(|c| same(&c.get_column_name(), name));
    let has_column = |name: &str| found.columns.iter().find(|c| same(&c.name, name));
    let mut renamed = BTreeMap::new();
    for column in columns {
        let name = column.get_column_name();
        if has_column(&name).is_some() {
            continue;
        }
        // As SeaORM keeps `renamed_from`.
        let old = column
            .get_column_spec()
            .comment
            .as_deref()
            .and_then(|comment| comment.rsplit_once("renamed_from \""))
            .and_then(|(_, old)| old.split_once('"'))
            .map(|(old, _)| old)
            .filter(|old| !has_field(old));
        if let Some(old) = old.and_then(has_column) {
            renamed.entry(old.name.clone()).or_insert(name);
        }
    }
    renamed
}

/// Returns the name of the table of an entity, without its schema.
fn table_name(entity: &Listed) -> String {
    name_of(entity.table.get_table_name())
}

/// Returns the name of a table, without its schema.
fn name_of(table: Option<&TableRef>) -> String {
    match table {
        Some(TableRef::Table(name, _)) => name.1.to_string(),
        _ => String::new(),
    }
}

/// Writes the enum types that PostgreSQL lacks, and names those with other values.
fn enums(
    backend: DbBackend,
    entity: &Listed,
    found: &[String],
    table: &str,
    steps: &mut Steps,
    left: &mut Vec<LeftOut>,
) {
    for statement in &entity.enums {
        let create = backend.build(statement).sql;
        let Some((name, _)) = create.split_once(" AS ") else {
            continue;
        };
        match found
            .iter()
            .find(|other| other.split_once(" AS ").is_some_and(|(other, _)| other == name))
        {
            Some(other) if *other != create => left.push(leave(
                table,
                None,
                format!("the enum has other values than `{other}`: change the type in a migration of your own"),
            )),
            Some(_) => {}
            None if steps.types.iter().any(|(up, _)| *up == create) => {}
            None => {
                let drop = name.replacen("CREATE", "DROP", 1);
                steps.types.push((create, drop));
            }
        }
    }
}

/// Writes the tables that do not exist, those that others refer to first.
fn new_tables(
    backend: DbBackend,
    mut waiting: Vec<&Listed>,
    exists: &dyn Fn(&str) -> bool,
    steps: &mut Steps,
    left: &mut Vec<LeftOut>,
) -> Vec<String> {
    let refers = |entity: &Listed| -> Vec<String> {
        let own = table_name(entity);
        entity
            .table
            .get_foreign_key_create_stmts()
            .iter()
            .map(|key| name_of(key.get_foreign_key().get_ref_table()))
            .filter(|other| *other != own)
            .collect()
    };
    // A table that refers to one that will not be there is not written either, and so on.
    loop {
        let names: Vec<String> = waiting.iter().map(|entity| table_name(entity)).collect();
        let mut gone = false;
        waiting.retain(|entity| {
            let missing = refers(entity)
                .into_iter()
                .find(|other| !exists(other) && !names.contains(other));
            let Some(missing) = missing else {
                return true;
            };
            let reason = format!(
                "it refers to `{missing}`, which does not exist and is not written: list its entity with \
                 `.entities(..)`, or create both in a migration of your own"
            );
            left.push(lack(&table_name(entity), None, reason));
            gone = true;
            false
        });
        if !gone {
            break;
        }
    }
    let mut written = Vec::new();
    while !waiting.is_empty() {
        let names: Vec<String> = waiting.iter().map(|entity| table_name(entity)).collect();
        let (mut ready, rest): (Vec<&Listed>, Vec<&Listed>) = waiting
            .iter()
            .copied()
            .partition(|entity| refers(entity).iter().all(|other| !names.contains(other)));
        waiting = rest;
        if ready.is_empty() {
            // Tables that refer to each other. SQLite takes a reference to a table that comes later.
            if backend == DbBackend::Sqlite {
                ready = std::mem::take(&mut waiting);
            } else {
                for entity in waiting {
                    let reason = "it and another new table refer to each other: create them in a migration of your own";
                    left.push(lack(&table_name(entity), None, reason));
                }
                return written;
            }
        }
        for entity in ready {
            written.push(table_name(entity));
            let drop = Table::drop()
                .table(Alias::new(table_name(entity)))
                .to_owned();
            steps
                .tables
                .push((backend.build(&entity.table).sql, backend.build(&drop).sql));
            for index in &entity.indexes {
                let name = index.get_index_spec().get_name().unwrap_or_default();
                steps
                    .tables
                    .push((backend.build(index).sql, drop_index(backend, name)));
            }
        }
    }
    written
}

/// Returns the statement that drops an index.
fn drop_index(backend: DbBackend, name: &str) -> String {
    backend.build(Index::drop().name(name)).sql
}

/// The comparison of an entity with the table that it has.
struct Existing<'a> {
    backend: DbBackend,
    entity: &'a Listed,
    name: String,
    found: &'a Found,
    /// The tables that a foreign key may refer to.
    available: &'a [String],
    /// The renamed columns, from the old name to the new one.
    renamed: BTreeMap<String, String>,
    /// The new columns that are not written, whose indexes and keys are not either.
    skipped: BTreeSet<String>,
}

impl Existing<'_> {
    /// Tells whether two names are the same to the database.
    fn same(&self, a: &str, b: &str) -> bool {
        a == b || (self.backend == DbBackend::Sqlite && a.eq_ignore_ascii_case(b))
    }

    /// Returns the column of the database with this name.
    fn column(&self, name: &str) -> Option<&FoundColumn> {
        self.found
            .columns
            .iter()
            .find(|column| self.same(&column.name, name))
    }

    /// Returns the names that columns of the database have after the renames.
    fn after_renames(&self, columns: &[String]) -> Vec<String> {
        columns
            .iter()
            .map(|column| self.renamed.get(column).unwrap_or(column).clone())
            .collect()
    }

    /// Writes the new and renamed columns, and names the other differences of columns.
    fn columns(&mut self, steps: &mut Steps, left: &mut Vec<LeftOut>) {
        let entity = self.entity;
        let columns = entity.table.get_columns();
        let mut added = false;
        for column in columns {
            let name = column.get_column_name();
            if let Some(found) = self.column(&name) {
                self.differences(column, found, left);
                continue;
            }
            let old = self.renamed.iter().find(|(_, new)| **new == name);
            if let Some(found) = old.and_then(|(old, _)| self.column(old)) {
                let rename = |from: &str, to: &str| {
                    let alter = Table::alter()
                        .table(Alias::new(&self.name))
                        .rename_column(Alias::new(from), Alias::new(to))
                        .to_owned();
                    self.backend.build(&alter).sql
                };
                steps
                    .renames
                    .push((rename(&found.name, &name), rename(&name, &found.name)));
                self.differences(column, found, left);
                continue;
            }
            let spec = column.get_column_spec();
            let reason = if spec.primary_key || spec.auto_increment {
                Some("a primary key cannot be added to a table: write its migration yourself")
            } else if spec.nullable == Some(false) && spec.default.is_none() {
                Some(
                    "the entity requires it and has no default, and the table may have rows. Add \
                     `#[sea_orm(default_value = ..)]` to the field and generate again, or make it an `Option`",
                )
            } else {
                None
            };
            let reason = reason.or_else(|| self.refused_default(&name, spec));
            let Some(kind) = column.get_column_type().filter(|_| reason.is_none()) else {
                let reason = reason.unwrap_or("its type is not known");
                left.push(lack(&self.name, Some(&name), reason));
                self.skipped.insert(name);
                continue;
            };
            // Without `UNIQUE`, which SQLite refuses here: the unique index follows.
            let mut add = ColumnDef::new_with_type(Alias::new(&name), kind.clone());
            if spec.nullable == Some(false) {
                add.not_null();
            }
            if let Some(default) = &spec.default {
                add.default(default.clone());
            }
            if let Some(extra) = &spec.extra {
                add.extra(extra.clone());
            }
            let up = Table::alter()
                .table(Alias::new(&self.name))
                .add_column(add)
                .to_owned();
            let down = Table::alter()
                .table(Alias::new(&self.name))
                .drop_column(Alias::new(&name))
                .to_owned();
            steps
                .columns
                .push((self.backend.build(&up).sql, self.backend.build(&down).sql));
            added = true;
        }
        for found in &self.found.columns {
            let is_kept = columns
                .iter()
                .any(|column| self.same(&column.get_column_name(), &found.name));
            if !is_kept && !self.renamed.contains_key(&found.name) {
                let hint = if added {
                    ". When a new column is this one under another name, put `#[sea_orm(renamed_from = \"..\")]` on \
                     its field and generate again"
                } else {
                    ""
                };
                let reason = format!("no field of the entity has this column: it is kept{hint}");
                left.push(leave(&self.name, Some(&found.name), reason));
            }
        }
    }

    /// Says why a new column cannot be added with its default: the statement would fail half way through a migration,
    /// which nothing takes back.
    fn refused_default(&self, name: &str, spec: &ColumnSpec) -> Option<&'static str> {
        let default = given_default(spec)?;
        let is_constant = matches!(default, Expr::Value(_) | Expr::Constant(_));
        if self.backend == DbBackend::Sqlite && !is_constant {
            return Some(
                "SQLite cannot add a column whose default is not a constant: write a migration that makes the table \
                 again",
            );
        }
        // Every row gets the default, so a unique key over such columns alone cannot be made.
        let is_new_with_default = |name: &str| {
            self.column(name).is_none()
                && self.entity.table.get_columns().iter().any(|column| {
                    self.same(&column.get_column_name(), name)
                        && given_default(column.get_column_spec()).is_some()
                })
        };
        let is_in_key = self.entity.indexes.iter().any(|index| {
            let columns = index.get_index_spec().get_column_names();
            index.is_unique_key()
                && columns.iter().any(|column| self.same(column, name))
                && columns.iter().all(|column| is_new_with_default(column))
        });
        if !(spec.unique || is_in_key) {
            return None;
        }
        Some(if is_constant {
            "it is unique and has a default, which every row would share: make it an `Option` without a default, or \
             write the migration yourself"
        } else {
            "it is unique and has a default of which it is not known whether rows would share it: write the migration \
             yourself"
        })
    }

    /// Names another type or `NOT NULL` of a column.
    fn differences(&self, column: &ColumnDef, found: &FoundColumn, left: &mut Vec<LeftOut>) {
        let name = column.get_column_name();
        let spec = column.get_column_spec();
        if let Some(kind) = column.get_column_type()
            && differ(self.backend, kind, &found.kind)
        {
            let reason = "the type of the column differs from that of the field: change it in a migration of your own";
            left.push(leave(&self.name, Some(&name), reason));
        }
        let required = spec.nullable == Some(false) || spec.primary_key;
        if required != found.not_null {
            let reason = if required {
                "the field is required and the column takes `NULL`: change it in a migration of your own"
            } else {
                "the field is an `Option` and the column is `NOT NULL`: change it in a migration of your own"
            };
            left.push(leave(&self.name, Some(&name), reason));
        }
    }

    /// Returns the indexes and unique keys that the entity declares, each with its statement.
    fn declared(&self) -> Vec<(String, Vec<String>, bool, IndexCreateStatement)> {
        let of_columns = self.entity.table.get_columns().iter().filter_map(|column| {
            let spec = column.get_column_spec();
            (spec.unique && !spec.primary_key).then(|| {
                let column = column.get_column_name();
                let name = format!("idx-{}-{column}", self.name);
                let index = Index::create()
                    .name(&name)
                    .table(Alias::new(&self.name))
                    .col(Alias::new(&column))
                    .unique()
                    .to_owned();
                (name, vec![column], true, index)
            })
        });
        let of_table = self.entity.indexes.iter().map(|index| {
            let spec = index.get_index_spec();
            let name = spec.get_name().unwrap_or_default().to_owned();
            (
                name,
                spec.get_column_names(),
                index.is_unique_key(),
                index.clone(),
            )
        });
        of_columns.chain(of_table).collect()
    }

    /// Writes the indexes and unique keys that the table lacks, and names those that the entity does not declare.
    async fn indexes(
        &self,
        db: &DatabaseConnection,
        steps: &mut Steps,
        left: &mut Vec<LeftOut>,
    ) -> Result<(), DbErr> {
        let mut used = BTreeSet::new();
        // A unique key is the same in any order of its columns.
        let sorted = |mut columns: Vec<String>, unique: bool| {
            if unique {
                columns.sort();
            }
            columns
        };
        for (name, columns, unique, index) in self.declared() {
            let is_skipped = columns.iter().any(|column| self.skipped.contains(column));
            let is_primary = unique
                && sorted(columns.clone(), true)
                    == sorted(self.after_renames(&self.found.primary), true);
            if is_skipped || is_primary {
                continue;
            }
            let wanted = sorted(columns, unique);
            let has_columns =
                |found: &FoundIndex| sorted(self.after_renames(&found.columns), unique) == wanted;
            let same =
                self.found.indexes.iter().position(|found| {
                    found.unique == unique && !found.partial && has_columns(found)
                });
            if let Some(at) = same {
                used.insert(at);
                continue;
            }
            let kept_as = stored(self.backend, &name);
            let other = self.found.indexes.iter().position(|found| {
                self.same(&found.name, kept_as) || (unique && found.unique && has_columns(found))
            });
            if let Some(at) = other {
                used.insert(at);
                let reason = "the database has an index of this name or these columns that is partial, or not unique in \
                              the same way: change it in a migration of your own";
                left.push(lack(&self.name, Some(&name), reason));
                continue;
            }
            // `sea-schema` gives only the constraints of PostgreSQL and no index, so the name decides there.
            if self.backend == DbBackend::Postgres
                && let Some(is_unique) = index_of_postgres(db, &self.name, kept_as).await?
            {
                if unique && !is_unique {
                    let reason = "the database has an index of this name that is not unique, or partial: drop it and add \
                                  the unique one in a migration of your own";
                    left.push(lack(&self.name, Some(&name), reason));
                }
                continue;
            }
            steps.indexes.push((
                self.backend.build(&index).sql,
                drop_index(self.backend, &name),
            ));
        }
        for (at, found) in self.found.indexes.iter().enumerate() {
            if !used.contains(&at) {
                let kind = if found.unique { "unique key" } else { "index" };
                let reason = format!("the entity declares no such {kind}: it is kept");
                left.push(leave(&self.name, Some(&found.name), reason));
            }
        }
        Ok(())
    }

    /// Writes the foreign keys that the table lacks, and names those that the entity does not declare.
    fn keys(
        &self,
        renames: &BTreeMap<String, BTreeMap<String, String>>,
        steps: &mut Steps,
        left: &mut Vec<LeftOut>,
    ) {
        let mut used = BTreeSet::new();
        for statement in self.entity.table.get_foreign_key_create_stmts() {
            let key = statement.get_foreign_key();
            let columns = key.get_columns();
            if columns.iter().any(|column| self.skipped.contains(column)) {
                continue;
            }
            let table = name_of(key.get_ref_table());
            let referenced = renames.iter().find(|(other, _)| self.same(other, &table));
            let after = |column: &String| {
                let new = referenced.and_then(|(_, renamed)| renamed.get(column));
                new.unwrap_or(column).clone()
            };
            let same = self.found.keys.iter().position(|found| {
                self.after_renames(&found.columns) == columns
                    && self.same(&found.table, &table)
                    && found.references.iter().map(after).collect::<Vec<_>>()
                        == key.get_ref_columns()
            });
            let name = columns.join(", ");
            if let Some((at, found)) = same.and_then(|at| Some((at, self.found.keys.get(at)?))) {
                used.insert(at);
                if found.on_delete != action(key.get_on_delete())
                    || found.on_update != action(key.get_on_update())
                {
                    let reason = format!(
                        "the foreign key to `{table}` has another `ON DELETE` or `ON UPDATE` than the relation: change \
                         it in a migration of your own"
                    );
                    left.push(leave(&self.name, Some(&name), reason));
                }
                continue;
            }
            if !self.available.iter().any(|other| self.same(other, &table)) {
                let reason = format!(
                    "the foreign key to `{table}` is not written: that table does not exist and is not written either"
                );
                left.push(lack(&self.name, Some(&name), reason));
                continue;
            }
            let Some(key_name) = key.get_name().filter(|_| self.backend != DbBackend::Sqlite)
            else {
                let reason = format!(
                    "the foreign key to `{table}` cannot be added to a table that exists: write a migration that makes \
                     the table again"
                );
                left.push(lack(&self.name, Some(&name), reason));
                continue;
            };
            let kept_as = stored(self.backend, key_name);
            let taken = self
                .found
                .keys
                .iter()
                .position(|found| found.name == kept_as);
            if let Some(at) = taken {
                used.insert(at);
                let reason = format!(
                    "the foreign key to `{table}` is not written: another foreign key of the table has the name \
                     `{kept_as}`. Drop that one and add this one in a migration of your own"
                );
                left.push(lack(&self.name, Some(&name), reason));
                continue;
            }
            let drop = ForeignKey::drop()
                .name(key_name)
                .table(Alias::new(&self.name))
                .to_owned();
            steps.keys.push((
                self.backend.build(statement).sql,
                self.backend.build(&drop).sql,
            ));
        }
        for (at, found) in self.found.keys.iter().enumerate() {
            if !used.contains(&at) {
                let reason = format!(
                    "no relation of the entity declares the foreign key to `{}`: it is kept",
                    found.table
                );
                left.push(leave(&self.name, Some(&found.columns.join(", ")), reason));
            }
        }
    }
}

/// A family of types, within which a difference is not certain.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Whole,
    Text,
    Floating,
    Decimal,
    Boolean,
    Date,
    Time,
    Timestamp,
    TimestampWithZone,
    Uuid,
    Json,
    Bytes,
}

/// Returns the family of a type, and the size that it names. `None` for a type that nothing is said about.
fn family(backend: DbBackend, kind: &ColumnType) -> Option<(Family, Option<(u32, u32)>)> {
    use ColumnType as T;
    // SQLite has one kind of whole number, whatever the name.
    let whole = |bytes| {
        (
            Family::Whole,
            (backend != DbBackend::Sqlite).then_some((bytes, 0)),
        )
    };
    Some(match kind {
        T::TinyInteger | T::TinyUnsigned | T::SmallInteger => whole(2),
        // PostgreSQL has no unsigned types, and `sea-query` takes the next larger one.
        T::SmallUnsigned if backend == DbBackend::Postgres => whole(4),
        T::Unsigned if backend == DbBackend::Postgres => whole(8),
        T::SmallUnsigned => whole(2),
        T::Integer | T::Unsigned => whole(4),
        T::BigInteger | T::BigUnsigned => whole(8),
        T::Char(length) => (Family::Text, length.map(|n| (n, 0))),
        T::String(StringLen::N(length)) => (Family::Text, Some((*length, 0))),
        T::String(_) | T::Text | T::Enum { .. } => (Family::Text, None),
        T::Float | T::Double => (Family::Floating, None),
        T::Decimal(size) | T::Money(size) => (Family::Decimal, *size),
        T::Boolean => (Family::Boolean, None),
        T::Date => (Family::Date, None),
        T::Time => (Family::Time, None),
        T::DateTime | T::Timestamp => (Family::Timestamp, None),
        T::TimestampWithTimeZone => (Family::TimestampWithZone, None),
        T::Uuid => (Family::Uuid, None),
        T::Json | T::JsonBinary => (Family::Json, None),
        T::Blob | T::Binary(_) | T::VarBinary(_) => (Family::Bytes, None),
        _ => return None,
    })
}

/// Tells whether two types certainly differ: other families, or two sizes that are both named.
fn differ(backend: DbBackend, entity: &ColumnType, found: &ColumnType) -> bool {
    match (family(backend, entity), family(backend, found)) {
        (Some((a, a_size)), Some((b, b_size))) => {
            a != b || matches!((a_size, b_size), (Some(x), Some(y)) if x != y)
        }
        _ => false,
    }
}

/// Reads the tables of the schema of the connection. Fails when the database does, and for a kind of database that this
/// does not compare.
async fn read(db: &DatabaseConnection) -> Result<Read, DbErr> {
    match db.get_database_backend() {
        #[cfg(feature = "sqlite")]
        DbBackend::Sqlite => read_sqlite(db).await,
        #[cfg(feature = "postgres")]
        DbBackend::Postgres => read_postgres(db).await,
        _ => Err(DbErr::Custom(
            "the tables of this kind of database cannot be read".to_owned(),
        )),
    }
}

/// Reads the tables of SQLite, without those of SQLite itself.
#[cfg(feature = "sqlite")]
async fn read_sqlite(db: &DatabaseConnection) -> Result<Read, DbErr> {
    use sea_schema::sqlite::discovery::SchemaDiscovery;

    let schema = SchemaDiscovery::discover_with(db)
        .await
        .map_err(|error| DbErr::Custom(format!("the tables cannot be read: {error:?}")))?
        .merge_indexes_into_table();
    let tables = schema
        .tables
        .into_iter()
        .filter(|table| !table.name.starts_with("sqlite_"))
        .map(|table| {
            let primary = table
                .columns
                .iter()
                .filter(|column| column.primary_key)
                .map(|column| column.name.clone())
                .collect();
            let found = Found {
                columns: table
                    .columns
                    .into_iter()
                    .map(|column| FoundColumn {
                        name: column.name,
                        kind: column.r#type,
                        not_null: column.not_null,
                    })
                    .collect(),
                indexes: table
                    .constraints
                    .into_iter()
                    .map(|index| FoundIndex {
                        name: index.index_name,
                        columns: index.columns,
                        unique: index.unique,
                        partial: index.partial != 0,
                    })
                    .collect(),
                keys: table
                    .foreign_keys
                    .into_iter()
                    .map(|key| FoundKey {
                        name: String::new(),
                        columns: key.from,
                        table: key.table,
                        references: key.to,
                        on_delete: action(Some(key.on_delete)),
                        on_update: action(Some(key.on_update)),
                    })
                    .collect(),
                primary,
            };
            (table.name, found)
        })
        .collect();
    Ok(Read {
        tables,
        ..Read::default()
    })
}

/// Reads the tables and enums of the current schema of PostgreSQL.
#[cfg(feature = "postgres")]
async fn read_postgres(db: &DatabaseConnection) -> Result<Read, DbErr> {
    use sea_orm::ConnectionTrait as _;

    use sea_orm::Statement;
    use sea_schema::postgres::discovery::SchemaDiscovery;

    let current = Statement::from_string(DbBackend::Postgres, "SELECT CURRENT_SCHEMA()::text");
    let current: String = db
        .query_one_raw(current)
        .await?
        .ok_or_else(|| DbErr::Custom("the connection has no schema".to_owned()))?
        .try_get_by_index(0)?;
    let schema = SchemaDiscovery::new_no_exec(&current)
        .discover_with(db)
        .await
        .map_err(|error| DbErr::Custom(format!("the tables cannot be read: {error}")))?;
    let tables = schema
        .tables
        .iter()
        .map(|table| {
            let found = Found {
                columns: table
                    .columns
                    .iter()
                    .map(|column| FoundColumn {
                        name: column.name.clone(),
                        kind: column.write_col_type(),
                        not_null: column.not_null.is_some(),
                    })
                    .collect(),
                indexes: table
                    .unique_constraints
                    .iter()
                    .map(|unique| FoundIndex {
                        name: unique.name.clone(),
                        columns: unique.columns.clone(),
                        unique: true,
                        partial: unique.is_partial,
                    })
                    .collect(),
                keys: table
                    .reference_constraints
                    .iter()
                    .map(|key| FoundKey {
                        name: key.name.clone(),
                        columns: key.columns.clone(),
                        table: key.table.clone(),
                        references: key.foreign_columns.clone(),
                        on_delete: action(key.on_delete.as_ref()),
                        on_update: action(key.on_update.as_ref()),
                    })
                    .collect(),
                primary: table
                    .primary_key_constraints
                    .iter()
                    .flat_map(|key| key.columns.clone())
                    .collect(),
            };
            (table.info.name.clone(), found)
        })
        .collect();
    let enums = schema
        .enums
        .iter()
        .map(|enumeration| DbBackend::Postgres.build(&enumeration.write()).sql)
        .collect();
    Ok(Read {
        tables,
        enums,
        schema: Some(current),
    })
}

#[cfg(all(test, feature = "postgres"))]
mod tests {
    use std::collections::BTreeMap;

    use sea_orm::{MockDatabase, Value};

    use super::*;

    /// A `u16` and a `u32` are not reported as different from the types that PostgreSQL has for them.
    #[test]
    fn unsigned_numbers_on_postgres() {
        let backend = DbBackend::Postgres;
        assert!(!differ(
            backend,
            &ColumnType::SmallUnsigned,
            &ColumnType::Integer
        ));
        assert!(!differ(
            backend,
            &ColumnType::Unsigned,
            &ColumnType::BigInteger
        ));
        assert!(!differ(
            backend,
            &ColumnType::TinyUnsigned,
            &ColumnType::SmallInteger
        ));
        assert!(differ(backend, &ColumnType::Unsigned, &ColumnType::Integer));
    }

    /// PostgreSQL has a long name cut to 63 bytes, without half a character; SQLite has it whole.
    #[test]
    fn long_names() {
        let name = format!("{}é", "a".repeat(62));
        assert_eq!(stored(DbBackend::Postgres, &name), "a".repeat(62));
        assert_eq!(stored(DbBackend::Postgres, "short"), "short");
        assert_eq!(stored(DbBackend::Sqlite, &name), name);
    }

    /// A unique key whose name a plain index has, which PostgreSQL does not list, is named and not passed over.
    #[tokio::test]
    async fn a_plain_index_under_the_name_of_a_unique_key() {
        let found = [("0", Value::Bool(Some(false)))];
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[BTreeMap::from(found)]])
            .into_connection();
        let mut table = Table::create();
        table
            .table(Alias::new("a"))
            .col(ColumnDef::new(Alias::new("b")).string().unique_key());
        let entity = Listed {
            schema: None,
            table,
            enums: Vec::new(),
            indexes: Vec::new(),
        };
        let found = Found::default();
        let existing = Existing {
            backend: DbBackend::Postgres,
            entity: &entity,
            name: "a".to_owned(),
            found: &found,
            available: &[],
            renamed: BTreeMap::new(),
            skipped: BTreeSet::new(),
        };
        let (mut steps, mut left) = (Steps::default(), Vec::new());
        existing.indexes(&db, &mut steps, &mut left).await.unwrap();
        assert!(steps.indexes.is_empty());
        let names: Vec<_> = left.iter().map(|left| left.name.as_deref()).collect();
        assert_eq!(names, [Some("idx-a-b")]);
    }
}
