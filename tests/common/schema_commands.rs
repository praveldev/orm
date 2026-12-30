//! The commands of the schema on the server of PostgreSQL.

use pravel::{ModuleOptions, Result};
use pravel_orm::{OrmOptions, cli::Cli};
use serde_json::Value;

use crate::server;

/// The server of the environment with every entity of `common/entities.rs`.
pub struct Listed;

impl ModuleOptions for Listed {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns the options of the server, with the entities.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(OrmOptions::new(server::url()).entities(crate::entities::everything))
    }
}

/// CO16 to CO18, CO22 and CO31 on a server: `schema:sync` makes what `schema:log` names, tables made from the entities
/// are not reported as different, and the `up` and `down` of `migration:generate` do what they say.
pub async fn the_tables_of_the_entities(db: &sea_orm::DatabaseConnection) {
    use sea_orm::ConnectionTrait as _;

    let run = |args: &'static [&'static str]| async move {
        let args: Vec<String> = args
            .iter()
            .chain(&["--json"])
            .map(|&a| a.to_owned())
            .collect();
        let (mut out, mut errors) = (Vec::new(), Vec::new());
        let cli = Cli::new().database::<Listed>();
        let code = cli.run_with(&args, &mut out, &mut errors).await;
        assert_eq!(String::from_utf8_lossy(&errors), "");
        let answer: Value = serde_json::from_slice(&out).unwrap();
        (code, answer)
    };
    let (code, first) = run(&["migration:generate"]).await;
    assert_eq!(code, 0, "{first}");
    for sql in first["up"].as_array().unwrap() {
        db.execute_unprepared(sql.as_str().unwrap()).await.unwrap();
    }
    let (code, answer) = run(&["migration:generate", "--check"]).await;
    assert_eq!(code, 0, "no false difference: {answer}");
    for sql in first["down"].as_array().unwrap() {
        db.execute_unprepared(sql.as_str().unwrap()).await.unwrap();
    }
    let (code, synced) = run(&["schema:sync", "--beside-migrations"]).await;
    assert_eq!(code, 0, "{synced}");
    let (code, answer) = run(&["migration:generate", "--check"]).await;
    assert_eq!(code, 0, "no false difference after sync: {answer}");
    let (_, log) = run(&["schema:log"]).await;
    // SeaORM does not see the plain indexes of PostgreSQL, and sends them each time: the server does nothing then.
    for statement in log["sync"].as_array().unwrap() {
        let sql = statement["sql"].as_str().unwrap();
        assert!(sql.starts_with("CREATE INDEX IF NOT EXISTS "), "{log}");
    }
}

/// The server of the environment, with the schema of [`drop_in_schema`] as the current one.
pub struct OwnSchema;

impl ModuleOptions for OwnSchema {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns the options.
    async fn create((): ()) -> Result<OrmOptions> {
        let url = server::url();
        let and = if url.contains('?') { '&' } else { '?' };
        Ok(OrmOptions::new(format!(
            "{url}{and}options[search_path]=cli_drop"
        )))
    }
}

/// `schema:drop` lists the tables of the current schema, deletes them with `--confirm` and leaves none.
pub async fn drop_in_schema(schema: &str) {
    assert_eq!(schema, "cli_drop", "the schema of `OwnSchema`");
    let run = |args: Vec<String>| async move {
        let (mut out, mut errors) = (Vec::new(), Vec::new());
        let cli = Cli::new().database::<OwnSchema>();
        let code = cli.run_with(&args, &mut out, &mut errors).await;
        let answer: Value = serde_json::from_slice(&out).unwrap();
        (code, answer)
    };
    let database = server::url();
    let database = database.split('?').next().unwrap_or_default();
    let database = database.rsplit('/').next().unwrap_or_default().to_owned();
    let drop = ["schema:drop", "--json", "--confirm", &database].map(str::to_owned);
    let (code, answer) = run(drop[..2].to_vec()).await;
    assert_eq!(
        (code, &answer["tables"]),
        (1, &serde_json::json!(["a", "b"])),
        "{answer}"
    );
    let (code, answer) = run(drop.to_vec()).await;
    assert_eq!(
        (code, &answer["dropped"]),
        (0, &serde_json::json!(true)),
        "{answer}"
    );
    let (_, answer) = run(drop[..2].to_vec()).await;
    assert_eq!(answer["tables"], serde_json::json!([]), "{answer}");
}

alone!(users, "k_users" {
    /// What orders refer to.
    #[sea_orm(unique)]
    pub code: i64,
});

alone!(renamed_users, "k_users" {
    /// `code` under another name.
    #[sea_orm(unique, renamed_from = "code")]
    pub ident: i64,
});

alone!(customers, "k_customers" {
    /// What orders refer to.
    #[sea_orm(unique)]
    pub code: i64,
});

/// Declares the orders, whose column refers to a column of another entity.
macro_rules! orders {
    ($module:ident, $table:literal, $column:ident, $target:literal, $to:literal $(, $on_delete:literal)?) => {
        entity!($module, $table {
            /// Refers to another row.
            pub $column: i64,
        }
            /// The relation.
            #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
            pub enum Relation {
                /// What the order belongs to.
                #[sea_orm(
                    belongs_to = $target,
                    from = "Column::UserId",
                    to = $to
                    $(, on_delete = $on_delete)?
                )]
                Target,
            }
        );
    };
}

orders!(
    orders,
    "k_orders",
    user_id,
    "super::users::Entity",
    "super::users::Column::Code"
);
orders!(
    moved_orders,
    "k_orders",
    user_id,
    "super::customers::Entity",
    "super::customers::Column::Code"
);
orders!(
    cascading_orders,
    "k_orders",
    user_id,
    "super::users::Entity",
    "super::users::Column::Code",
    "Cascade"
);
orders!(
    orders_of_renamed,
    "k_orders",
    user_id,
    "super::renamed_users::Entity",
    "super::renamed_users::Column::Ident"
);

/// Declares an entity with an index and a foreign key whose names are longer than 63 bytes.
macro_rules! long {
    ($module:ident, $target:literal, $to:literal) => {
        entity!($module, "k_long_names_of_a_table" {
            /// Its index and its key have long names.
            #[sea_orm(indexed, column_name = "a_column_with_a_very_long_name_to_be_cut_é")]
            pub user_id: i64,
        }
            /// The relation.
            #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
            pub enum Relation {
                /// What the row belongs to.
                #[sea_orm(belongs_to = $target, from = "Column::UserId", to = $to)]
                Target,
            }
        );
    };
}

long!(
    long_names,
    "super::users::Entity",
    "super::users::Column::Code"
);
long!(
    moved_long_names,
    "super::customers::Entity",
    "super::customers::Column::Code"
);

/// Declares the options of the server with a list of entities.
macro_rules! listed {
    ($name:ident, $($entity:ident),+) => {
        /// The server of the environment with these entities.
        pub struct $name;

        impl ModuleOptions for $name {
            type Options = OrmOptions;
            type Imports = ();

            /// Returns the options of the server, with the entities.
            async fn create((): ()) -> Result<OrmOptions> {
                Ok(OrmOptions::new(server::url())
                    .entities(|list| list$(.register($entity::Entity))+))
            }
        }
    };
}

listed!(First, users, customers, orders);
listed!(Moved, users, customers, moved_orders);
listed!(Cascading, users, customers, cascading_orders);
listed!(Renamed, renamed_users, customers, orders_of_renamed);
listed!(Long, users, customers, long_names);
listed!(MovedLong, users, customers, moved_long_names);

/// Runs a command with `--json` on the database of `O`, and returns its exit code and answer.
async fn answer<O: ModuleOptions<Options = OrmOptions, Imports = ()>>(
    args: &[&str],
) -> (u8, Value) {
    let args: Vec<String> = args
        .iter()
        .chain(&["--json"])
        .map(|&a| a.to_owned())
        .collect();
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let cli = Cli::new().database::<O>();
    let code = cli.run_with(&args, &mut out, &mut errors).await;
    assert_eq!(String::from_utf8_lossy(&errors), "");
    (code, serde_json::from_slice(&out).unwrap())
}

/// Makes what `migration:generate` writes for `O`, as `migration:run` would: every statement must succeed.
async fn migrate<O: ModuleOptions<Options = OrmOptions, Imports = ()>>(
    db: &sea_orm::DatabaseConnection,
) -> Value {
    use sea_orm::ConnectionTrait as _;

    let (_, generated) = answer::<O>(&["migration:generate"]).await;
    for sql in generated["up"].as_array().unwrap() {
        db.execute_unprepared(sql.as_str().unwrap()).await.unwrap();
    }
    generated
}

/// Asserts that for `O` nothing is written and `table` has one foreign key left out, whose reason holds `reason`.
async fn a_key_is_left_out<O: ModuleOptions<Options = OrmOptions, Imports = ()>>(
    db: &sea_orm::DatabaseConnection,
    table: &str,
    reason: &str,
) {
    let generated = migrate::<O>(db).await;
    assert_eq!(generated["up"], serde_json::json!([]), "{generated}");
    // The database may have tables of other tests, which have no entity.
    let left: Vec<&Value> = generated["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|left| left["table"] == table)
        .collect();
    assert_eq!(left.len(), 1, "{generated}");
    assert!(
        left[0]["reason"].as_str().unwrap().contains(reason),
        "{generated}"
    );
}

/// A relation that changes its target keeps the name of its key, so the new key is left out; `schema:sync` says that
/// it is not done and points to no migration; an `ON DELETE` that differs is named.
pub async fn a_key_under_a_taken_name(db: &sea_orm::DatabaseConnection) {
    migrate::<First>(db).await;
    a_key_is_left_out::<Moved>(db, "k_orders", "`fk-k_orders-user_id`").await;
    let (code, synced) = answer::<Moved>(&["schema:sync", "--beside-migrations"]).await;
    assert_eq!(
        (code, &synced["done"], &synced["not_done"]),
        (0, &serde_json::json!(false), &Value::Null),
        "{synced}"
    );
    a_key_is_left_out::<Cascading>(db, "k_orders", "ON DELETE").await;
}

/// A referenced column that is renamed keeps its key: only the rename is written.
pub async fn a_renamed_referenced_column(db: &sea_orm::DatabaseConnection) {
    migrate::<First>(db).await;
    let generated = migrate::<Renamed>(db).await;
    let up = generated["up"].as_array().unwrap();
    assert_eq!(up.len(), 1, "{generated}");
    assert!(
        up[0].as_str().unwrap().contains("RENAME COLUMN"),
        "{generated}"
    );
    let (code, answer) = answer::<Renamed>(&["migration:generate", "--check"]).await;
    assert_eq!(code, 0, "{answer}");
}

/// Names that PostgreSQL cuts to 63 bytes are found again, those of indexes and of foreign keys.
pub async fn names_that_are_cut(db: &sea_orm::DatabaseConnection) {
    migrate::<Long>(db).await;
    let (code, again) = answer::<Long>(&["migration:generate", "--check"]).await;
    assert_eq!((code, &again["up"]), (0, &serde_json::json!([])), "{again}");
    a_key_is_left_out::<MovedLong>(db, "k_long_names_of_a_table", "has the name").await;
}
