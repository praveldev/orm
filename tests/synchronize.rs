//! What `synchronize` does to a table that exists, on SQLite: what the documentation of
//! `OrmOptions::synchronize` says.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Folder, MainDb};
use pravel_orm::{Database, Entities, OrmOptions, sea_orm};
use sea_orm::ConnectionTrait;

/// Declares one version of the table `people`, with a key and these fields.
macro_rules! version {
    ($name:ident { $($(#[$attribute:meta])* $field:ident: $type:ty),* $(,)? }) => {
        /// One version of the table.
        mod $name {
            use pravel_orm::prelude::*;

            /// One person.
            #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
            #[sea_orm(table_name = "people")]
            pub struct Model {
                /// The key.
                #[sea_orm(primary_key)]
                pub id: i64,
                $(
                    /// A column.
                    $(#[$attribute])*
                    pub $field: $type,
                )*
            }

            /// No relations are declared.
            #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
            pub enum Relation {}

            impl ActiveModelBehavior for ActiveModel {}
        }
    };
}

version!(plain { name: String });
version!(unique {
    #[sea_orm(unique)]
    name: String,
});
version!(grouped {
    #[sea_orm(unique_key = "name")]
    name: String,
});
version!(renamed {
    #[sea_orm(renamed_from = "name")]
    title: String,
});
version!(with_default {
    name: String,
    #[sea_orm(default_value = 7)]
    age: i64,
});
version!(without_default {
    name: String,
    age: i64,
});
version!(new_unique {
    name: String,
    #[sea_orm(unique)]
    mail: Option<String>,
});
version!(new_unique_default {
    name: String,
    #[sea_orm(unique, default_value = "none, not UNIQUE")]
    mail: String,
});
version!(new_unique_quoted {
    name: String,
    #[sea_orm(unique, column_name = "a \"UNIQUE\" (mail)")]
    mail: Option<String>,
});
version!(new_group {
    name: String,
    #[sea_orm(unique_key = "mail")]
    mail: Option<String>,
});

version!(renamed_unique {
    #[sea_orm(unique, renamed_from = "name")]
    title: String,
});
version!(renamed_group {
    #[sea_orm(unique_key = "name", renamed_from = "name")]
    title: String,
});

version!(clash {
    #[sea_orm(unique_key = "mail")]
    name: String,
    #[sea_orm(unique)]
    mail: Option<String>,
});

/// The entities of one start.
type Register = fn(Entities) -> Entities;

/// Starts on the database of `url` with these entities.
async fn start(url: &str, register: Register) -> Result<Database<MainDb>, String> {
    let options = OrmOptions::new(url).retry_attempts(1).synchronize(register);
    Database::connect(&options)
        .await
        .map_err(|error| error.to_string())
}

/// Creates the table of `first` with one row, runs `statements`, and starts twice with `second`. Returns the
/// database of the second of these starts, or the error of the first.
async fn change(
    name: &str,
    first: Register,
    statements: &[&str],
    second: Register,
) -> Result<(Folder, Database<MainDb>), String> {
    let folder = Folder::new(name);
    let url = folder.url("db.sqlite");
    let db = start(&url, first).await.unwrap();
    db.connection()
        .execute_unprepared("INSERT INTO people (name) VALUES ('Ada')")
        .await
        .unwrap();
    for statement in statements {
        db.connection().execute_unprepared(statement).await.unwrap();
    }
    drop(db);
    drop(start(&url, second).await?);
    Ok((folder, start(&url, second).await.unwrap()))
}

/// Says whether a second row with the same value in `column` is refused.
async fn is_unique(db: &Database<MainDb>, column: &str) -> bool {
    let row = "INSERT INTO people";
    let (columns, values) = if column == "mail" {
        ("name, mail", "'x', 'x'")
    } else {
        (column, "'x'")
    };
    let statement = format!("{row} ({columns}) VALUES ({values})");
    db.connection()
        .execute_unprepared(&statement)
        .await
        .unwrap();
    db.connection()
        .execute_unprepared(&statement)
        .await
        .is_err()
}

/// A `unique_key` group is added to a table that exists, and removed from it.
#[tokio::test]
async fn a_unique_key_group_comes_and_goes() {
    let plain: Register = |s| s.register(plain::Entity);
    let grouped: Register = |s| s.register(grouped::Entity);
    let (_folder, db) = change("sync-group-added", plain, &[], grouped)
        .await
        .unwrap();
    assert!(is_unique(&db, "name").await);
    let (_folder, db) = change("sync-group-removed", grouped, &[], plain)
        .await
        .unwrap();
    assert!(!is_unique(&db, "name").await);
}

/// A `unique` column stays unique, also after the entity no longer says so.
#[tokio::test]
async fn a_unique_column_stays() {
    let unique: Register = |s| s.register(unique::Entity);
    for (name, second) in [
        ("sync-unique-stays", unique),
        ("sync-unique-removed", |s: Entities| {
            s.register(plain::Entity)
        }),
    ] {
        let (_folder, db) = change(name, unique, &[], second).await.unwrap();
        assert!(is_unique(&db, "name").await, "{name}");
    }
}

/// A unique index that the entity does not declare is dropped, whoever made it.
#[tokio::test]
async fn an_undeclared_unique_index_is_dropped() {
    let plain: Register = |s| s.register(plain::Entity);
    let index = "CREATE UNIQUE INDEX mine ON people (name)";
    let (_folder, db) = change("sync-own-index", plain, &[index], plain)
        .await
        .unwrap();
    assert!(!is_unique(&db, "name").await);
}

/// `renamed_from` renames the column and keeps its values.
#[tokio::test]
async fn renamed_from_renames_a_column() {
    let plain: Register = |s| s.register(plain::Entity);
    let (_folder, db) = change("sync-renamed", plain, &[], |s| s.register(renamed::Entity))
        .await
        .unwrap();
    let rows = db.repository::<renamed::Entity>().find_all().await.unwrap();
    assert_eq!(rows.first().unwrap().title, "Ada");
}

/// A new column of a table with rows needs a default or `Option`.
#[tokio::test]
async fn new_columns_of_a_table_with_rows() {
    let plain: Register = |s| s.register(plain::Entity);
    let (_folder, db) = change("sync-default", plain, &[], |s| {
        s.register(with_default::Entity)
    })
    .await
    .unwrap();
    let rows = db
        .repository::<with_default::Entity>()
        .find_all()
        .await
        .unwrap();
    assert_eq!(rows.first().unwrap().age, 7);

    let (_folder, db) = change("sync-new-group", plain, &[], |s| {
        s.register(new_group::Entity)
    })
    .await
    .unwrap();
    assert!(is_unique(&db, "mail").await);

    let without: Register = |s| s.register(without_default::Entity);
    let error = change("sync-no-default", plain, &[], without).await;
    let error = error.err().unwrap();
    assert!(error.contains("Cannot add a NOT NULL column"), "{error}");
}

/// A new `unique` column is added with its index, on an empty table and with rows, whatever its name.
#[tokio::test]
async fn a_new_unique_column() {
    let plain: Register = |s| s.register(plain::Entity);
    let empty = "DELETE FROM people";
    let second_row = "INSERT INTO people (name) VALUES ('Bob')";
    let cases: [(&str, &[&str], Register, &str); 4] = [
        (
            "sync-unique-empty",
            &[empty],
            |s| s.register(new_unique::Entity),
            "mail",
        ),
        (
            "sync-unique-nulls",
            &[second_row],
            |s| s.register(new_unique::Entity),
            "mail",
        ),
        (
            "sync-unique-default",
            &[],
            |s| s.register(new_unique_default::Entity),
            "mail",
        ),
        (
            "sync-unique-quoted",
            &[second_row],
            |s| s.register(new_unique_quoted::Entity),
            "a \"UNIQUE\" (mail)",
        ),
    ];
    for (name, statements, second, column) in cases {
        // `change` starts twice: the second start changes nothing.
        let (_folder, db) = change(name, plain, statements, second).await.unwrap();
        let indexes: Vec<String> = db
            .query_tuples(
                "SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'people'",
                [],
            )
            .await
            .unwrap();
        assert_eq!(indexes, [format!("idx-people-{column}")], "{name}");
        let insert = format!(
            "INSERT INTO people (name, \"{}\") VALUES ('x', 'x')",
            column.replace('"', "\"\"")
        );
        db.connection().execute_unprepared(&insert).await.unwrap();
        assert!(db.connection().execute_unprepared(&insert).await.is_err());
    }
}

/// Rows that would share the default stop every start with the same error, until they differ.
#[tokio::test]
async fn a_default_that_rows_would_share() {
    let folder = Folder::new("sync-unique-shared");
    let url = folder.url("db.sqlite");
    let db = start(&url, |s| s.register(plain::Entity)).await.unwrap();
    db.connection()
        .execute_unprepared("INSERT INTO people (name) VALUES ('Ada'), ('Bob')")
        .await
        .unwrap();
    drop(db);
    let second: Register = |s| s.register(new_unique_default::Entity);
    for _ in 0..2 {
        let error = start(&url, second).await.err().unwrap();
        assert!(
            error.contains("UNIQUE constraint failed: people.mail"),
            "{error}"
        );
    }
    let db: Database<MainDb> = Database::connect(&OrmOptions::new(&url)).await.unwrap();
    db.connection()
        .execute_unprepared("UPDATE people SET mail = name")
        .await
        .unwrap();
    drop(db);
    let db = start(&url, second).await.unwrap();
    assert!(is_unique(&db, "mail").await);
}

/// A unique key of a renamed column holds after one start, and a second one changes nothing.
#[tokio::test]
async fn a_rename_keeps_the_unique_key() {
    let plain: Register = |s| s.register(plain::Entity);
    let cases: [(&str, Register, Register); 2] = [
        (
            "sync-rename-unique",
            |s| s.register(unique::Entity),
            |s| s.register(renamed_unique::Entity),
        ),
        (
            "sync-rename-group",
            |s| s.register(grouped::Entity),
            |s| s.register(renamed_group::Entity),
        ),
    ];
    let schema = "SELECT sql FROM sqlite_master WHERE type = 'index' ORDER BY name";
    for (name, first, second) in cases {
        let folder = Folder::new(name);
        let url = folder.url("db.sqlite");
        // The key is added to a table that exists: an index that can be dropped.
        drop(start(&url, plain).await.unwrap());
        drop(start(&url, first).await.unwrap());
        let db = start(&url, second).await.unwrap();
        let once: Vec<String> = db.query_tuples(schema, []).await.unwrap();
        drop(db);
        let db = start(&url, second).await.unwrap();
        let twice: Vec<String> = db.query_tuples(schema, []).await.unwrap();
        assert_eq!(once, twice, "{name}");
        assert!(is_unique(&db, "title").await, "{name}");
    }
}

/// A `unique_key` group that has the name of the index of a new unique column stops every start, before the column.
#[tokio::test]
async fn a_taken_index_name_stops_the_start() {
    let folder = Folder::new("sync-clash");
    let url = folder.url("db.sqlite");
    drop(start(&url, |s| s.register(grouped::Entity)).await.unwrap());
    let db = start(&url, |s| s.register(plain::Entity)).await.unwrap();
    db.connection()
        .execute_unprepared("CREATE UNIQUE INDEX \"idx-people-mail\" ON people (name)")
        .await
        .unwrap();
    drop(db);
    for _ in 0..2 {
        let error = start(&url, |s| s.register(clash::Entity)).await.err();
        let error = error.unwrap();
        assert!(error.contains("`idx-people-mail`"), "{error}");
        assert!(error.contains("the group `unique = \"..\"`"), "{error}");
    }
}

/// A partial unique index and a unique index of an expression are not seen for what they are, and dropped.
#[tokio::test]
async fn partial_and_expression_indexes_are_dropped() {
    let plain: Register = |s| s.register(plain::Entity);
    for (name, index) in [
        (
            "sync-partial",
            "CREATE UNIQUE INDEX mine ON people (name) WHERE name <> ''",
        ),
        (
            "sync-expression",
            "CREATE UNIQUE INDEX mine ON people (lower(name))",
        ),
    ] {
        let (_folder, db) = change(name, plain, &[index], plain).await.unwrap();
        assert!(!is_unique(&db, "name").await, "{name}");
    }
}
