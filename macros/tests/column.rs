//! `#[column(..)]`, and the constants for columns, on SQLite in memory.

// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]
#![deny(missing_docs, unused, unreachable_pub, clippy::all)]

use pravel::{ModuleOptions, prelude::*};
use pravel_orm::{
    Database, OrmOptions,
    prelude::*,
    sea_orm::{DbBackend, ExprTrait, Iterable, JoinType, QueryOrder, QuerySelect, QueryTrait},
};
use serde::{Deserialize, Serialize};

// With the schemas of `pravel-orm`, a type of a column needs one of its own.
/// A price, which the macro does not know: it can have every type and default.
#[pravel::interface(response)]
#[derive(pravel_orm::__private::schemars::JsonSchema)]
#[schemars(crate = "pravel_orm::__private::schemars")]
#[derive(Clone, Copy, Debug, PartialEq, DeriveValueType)]
pub struct Price(pub f64);

/// A document as text.
#[pravel::interface(response)]
#[derive(pravel_orm::__private::schemars::JsonSchema)]
#[schemars(crate = "pravel_orm::__private::schemars")]
#[derive(Clone, Debug, PartialEq, Eq, DeriveValueType)]
pub struct Document(pub String);

/// Writes the same table with each attribute.
mod products {
    use super::{Document, Price};
    use pravel_orm::prelude::*;

    /// Has every setting of `#[column]`.
    #[entity("products")]
    pub(crate) struct Product {
        #[primary_key]
        #[column(name = "product_id")]
        pub(crate) id: i64,
        #[column(name = "full_name", type = "varchar(40)")]
        pub(crate) name: String,
        #[column(type = "text", default = "")]
        pub(crate) notes: String,
        #[column(type = "char(3)", default = "EUR", comment = "In ISO 4217")]
        pub(crate) currency: Option<String>,
        #[column(type = "decimal(16, 4)", default = -1.5)]
        pub(crate) price: Price,
        #[column(type = "jsonb")]
        pub(crate) details: Option<Document>,
        #[column(default = 7, index)]
        pub(crate) stock: i32,
        #[column(default = true)]
        pub(crate) active: bool,
        #[column(default = CURRENT_TIMESTAMP)]
        pub(crate) created_at: ChronoDateTimeUtc,
        #[column(default = sql("(1 + 1)"))]
        pub(crate) sum: i64,
        #[column(unique = "place")]
        pub(crate) shelf: i64,
        #[column(unique = "place", renamed_from = "pos")]
        pub(crate) position: i64,
        #[column]
        pub(crate) plain: i64,
        #[column()]
        pub(crate) empty: Option<i64>,
    }

    /// The same as SeaORM asks for it.
    pub(crate) mod by_hand {
        use super::{Document, Price};
        use pravel_orm::prelude::*;

        /// One row.
        #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
        #[sea_orm(table_name = "products")]
        pub(crate) struct Model {
            #[sea_orm(primary_key, column_name = "product_id")]
            pub(crate) id: i64,
            #[sea_orm(
                column_name = "full_name",
                column_type = "String(sea_orm::sea_query::StringLen::N(40))"
            )]
            pub(crate) name: String,
            #[sea_orm(column_type = "Text", default_value = "")]
            pub(crate) notes: String,
            #[sea_orm(
                column_type = "Char(Some(3))",
                default_value = "EUR",
                comment = "In ISO 4217"
            )]
            pub(crate) currency: Option<String>,
            #[sea_orm(column_type = "Decimal(Some((16, 4)))", default_value = -1.5)]
            pub(crate) price: Price,
            #[sea_orm(column_type = "JsonBinary")]
            pub(crate) details: Option<Document>,
            #[sea_orm(default_value = 7, indexed)]
            pub(crate) stock: i32,
            #[sea_orm(default_value = true)]
            pub(crate) active: bool,
            #[sea_orm(default_expr = "Expr::cust(\"CURRENT_TIMESTAMP\")")]
            pub(crate) created_at: ChronoDateTimeUtc,
            #[sea_orm(default_expr = "Expr::cust(\"(1 + 1)\")")]
            pub(crate) sum: i64,
            #[sea_orm(unique_key = "place")]
            pub(crate) shelf: i64,
            #[sea_orm(unique_key = "place", renamed_from = "pos")]
            pub(crate) position: i64,
            pub(crate) plain: i64,
            pub(crate) empty: Option<i64>,
        }

        /// No relations are declared.
        #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
        pub(crate) enum Relation {}

        impl ActiveModelBehavior for ActiveModel {}
    }
}
use products::{Product, by_hand, product};

/// Has settings beside the other attributes.
#[entity("items")]
struct Item {
    #[primary_key]
    #[column(name = "item_id")]
    id: i64,
    #[belongs_to(Product, on_delete = Cascade)]
    #[column(name = "product")]
    product_id: i64,
    #[unique]
    #[column(name = "place_code", unique = "code")]
    code: String,
    #[column(name = "amount")]
    #[sea_orm(extra = "CHECK (amount > 0)")]
    count: i64,
    #[delete_date]
    #[column(name = "gone_at")]
    deleted_at: Option<ChronoDateTimeUtc>,
}

/// Rows whose columns have the names of other things.
#[allow(non_snake_case)]
mod hard {
    use super::*;

    /// A row with the name of a column of the other one.
    #[entity("users")]
    pub(crate) struct User {
        #[primary_key]
        pub(crate) id: i64,
    }

    /// Has the name of a column.
    #[derive(
        Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum, Serialize, Deserialize,
    )]
    #[sea_orm(rs_type = "String", db_type = "Text")]
    #[derive(pravel_orm::__private::schemars::JsonSchema)]
    #[schemars(crate = "pravel_orm::__private::schemars")]
    pub(crate) enum Status {
        /// Is not sent.
        #[sea_orm(string_value = "draft")]
        Draft,
    }

    /// Has the name of a column too, and is a function as a value.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Amount(pub(crate) i64);

    /// Has columns called as types and values of the prelude, of the module and of this file. SeaORM itself refuses one
    /// called `err`.
    #[entity("words")]
    #[derive(Serialize, Deserialize)]
    pub(crate) struct Word {
        #[primary_key]
        pub(crate) id: i64,
        pub(crate) entity: i64,
        pub(crate) some: i64,
        pub(crate) none: Option<i64>,
        pub(crate) ok: i64,
        pub(crate) column: i64,
        pub(crate) model: i64,
        pub(crate) active_model: i64,
        pub(crate) primary_key: i64,
        pub(crate) relation: i64,
        pub(crate) string: String,
        pub(crate) result: i64,
        pub(crate) option: Option<i64>,
        pub(crate) vec: i64,
        pub(crate) set: i64,
        pub(crate) unchanged: i64,
        pub(crate) value: i64,
        pub(crate) default: i64,
        #[column(default = "draft")]
        pub(crate) status: Status,
        #[sea_orm(default_expr = "Expr::value(super::Amount(3).0)")]
        pub(crate) amount: i64,
        #[belongs_to(User)]
        pub(crate) user: Option<i64>,
        pub(crate) r#type: i64,
        #[sea_orm(enum_name = "Other")]
        pub(crate) renamed: i64,
        #[sea_orm(ignore)]
        pub(crate) computed: i64,
        pub(crate) externalID: i64,
        #[cfg(any())]
        pub(crate) twice: i64,
        #[cfg(not(any()))]
        pub(crate) twice: String,
        #[cfg_attr(all(), cfg(any()))]
        pub(crate) never: i64,
    }
}
use hard::{User, Word, word};

/// The database of the tests.
struct MainDb;

impl ModuleOptions for MainDb {
    type Options = OrmOptions;
    type Imports = ();

    /// Returns a database in memory with the tables.
    async fn create((): ()) -> Result<OrmOptions> {
        Ok(options())
    }
}

/// Returns the options of a database in memory with every table of this file.
fn options() -> OrmOptions {
    OrmOptions::new("sqlite::memory:").synchronize(|schema| {
        schema
            .register(Product)
            .register(Item)
            .register(User)
            .register(Word)
    })
}

/// Returns a new database.
async fn database() -> Database<MainDb> {
    Database::connect(&options()).await.unwrap()
}

/// Inserts a product, and gives only the columns without a default.
async fn add_product(db: &Database<MainDb>, position: i64) -> Result<Product> {
    let row = product::ActiveModel {
        name: Set("Tea".to_owned()),
        shelf: Set(1),
        position: Set(position),
        plain: Set(0),
        ..Default::default()
    };
    db.repository::<Product>().insert(row).await
}

/// CL1: every setting is the one of SeaORM.
#[test]
fn settings_are_those_of_sea_orm() {
    let by_hand: Vec<_> = by_hand::Column::iter().collect();
    assert_eq!(product::Column::iter().count(), by_hand.len());
    for (own, by_hand) in product::Column::iter().zip(by_hand) {
        assert_eq!(own.to_string(), by_hand.to_string());
        assert_eq!(own.def(), by_hand.def(), "{own:?}");
    }
}

/// CL1, CL6 and CL8: the database writes the defaults, values and SQL, and refuses a group twice.
#[tokio::test]
async fn defaults_are_written() {
    let db = database().await;
    let before = db.query_one_tuple::<String>("SELECT CURRENT_TIMESTAMP", []);
    let before = before.await.unwrap();
    let row = add_product(&db, 1).await.unwrap();
    assert_eq!(
        (row.id, row.name.as_str(), row.notes.as_str()),
        (1, "Tea", "")
    );
    assert_eq!(row.currency.as_deref(), Some("EUR"));
    assert_eq!((row.price, row.stock, row.active), (Price(-1.5), 7, true));
    assert_eq!((row.sum, row.details, row.empty), (2, None, None));
    // The moment of the row and not the word as a text.
    assert!(row.created_at.format("%F %T").to_string() >= before.unwrap());
    assert!(add_product(&db, 1).await.is_err());
    assert_eq!(add_product(&db, 2).await.unwrap().id, 2);
}

/// CL9 and CL10: settings beside `#[sea_orm(..)]` and beside each other attribute.
#[tokio::test]
async fn settings_beside_other_attributes() {
    let names = item::Column::iter().map(|column| column.to_string());
    assert_eq!(
        names.collect::<Vec<_>>(),
        ["item_id", "product", "place_code", "amount", "gone_at"]
    );
    let db = database().await;
    let product = add_product(&db, 1).await.unwrap();
    let items = db.soft_delete_repository::<Item>();
    let item = |code: &str, count| item::ActiveModel {
        product_id: Set(product.id),
        code: Set(code.to_owned()),
        count: Set(count),
        ..Default::default()
    };
    assert!(items.insert(item("a", 0)).await.is_err());
    let row = items.insert(item("a", 1)).await.unwrap();
    assert!(items.insert(item("a", 1)).await.is_err());
    assert_eq!((row.id, row.code.as_str(), row.count), (1, "a", 1));
    let c = items.connection();
    let found = row.find_related(Product).one(c).await.unwrap();
    assert_eq!(found.unwrap(), product);
    assert!(items.soft_delete_by_id(row.id).await.unwrap());
    let found = Item::find_by_id(row.id).one(c).await.unwrap().unwrap();
    assert!(found.deleted_at.is_some());
    assert_eq!(Item::find_not_deleted().all(c).await.unwrap(), []);
}

/// Returns the SQL of a query with its values.
fn sql(query: impl QueryTrait) -> String {
    query.build(DbBackend::Sqlite).to_string()
}

/// CC1 and CC5: a constant is the variant, wherever a query takes a column.
#[test]
fn constants_are_the_variants() {
    let condition = item::Count.gt(1).and(product::Name.eq("Tea"));
    let short = Item::find(condition)
        .select_only()
        .column(item::ProductId)
        .column_as(item::Id.count(), "items")
        .join(JoinType::InnerJoin, item::Relation::Product.def())
        .group_by(item::ProductId)
        .order_by_desc(item::ProductId);
    let long = Item::find_all()
        .select_only()
        .column(item::Column::ProductId)
        .column_as(item::Column::Id.count(), "items")
        .join(JoinType::InnerJoin, item::Relation::Product.def())
        .filter(
            item::Column::Count
                .gt(1)
                .and(product::Column::Name.eq("Tea")),
        )
        .group_by(item::Column::ProductId)
        .order_by_desc(item::Column::ProductId);
    let text = sql(short);
    assert!(text.contains("\"full_name\" = 'Tea'"), "{text}");
    assert_eq!(text, sql(long));
}

/// CC1 to CC4: columns with names that are taken, renamed, conditional or no columns.
#[tokio::test]
async fn hard_names_of_columns() {
    let pairs = [
        (word::Column, word::Column::Column),
        (word::ActiveModel, word::Column::ActiveModel),
        (word::PrimaryKey, word::Column::PrimaryKey),
        (word::Relation, word::Column::Relation),
        (word::String, word::Column::String),
        (word::Result, word::Column::Result),
        (word::Option, word::Column::Option),
        (word::Vec, word::Column::Vec),
        (word::Set, word::Column::Set),
        (word::Status, word::Column::Status),
        (word::User, word::Column::User),
        (word::Type, word::Column::Type),
        (word::Other, word::Column::Other),
        (word::ExternalId, word::Column::ExternalId),
        (word::Twice, word::Column::Twice),
    ];
    for (constant, variant) in pairs {
        assert_eq!(constant.to_string(), variant.to_string());
    }
    let db = database().await;
    let user = db
        .repository::<User>()
        .insert(User { id: 4 })
        .await
        .unwrap();
    let row = Word {
        id: 1,
        entity: 1,
        some: 2,
        none: None,
        ok: 3,
        column: 5,
        model: 6,
        active_model: 7,
        primary_key: 8,
        relation: 9,
        string: "text".to_owned(),
        result: 10,
        option: Some(11),
        vec: 12,
        set: 13,
        unchanged: 14,
        value: 15,
        default: 16,
        status: hard::Status::Draft,
        amount: 17,
        user: Some(user.id),
        r#type: 18,
        renamed: 19,
        computed: 0,
        externalID: 20,
        twice: "a".to_owned(),
    };
    let words = db.repository::<Word>();
    assert_eq!(words.insert(row.clone()).await.unwrap(), row);
    let found = words
        .find(
            word::Column::Entity
                .eq(1)
                .and(word::Column::Model.eq(6))
                .and(word::Status.eq(row.status)),
        )
        .await;
    assert_eq!(found.unwrap(), std::slice::from_ref(&row));
    let c = db.connection();
    assert_eq!(row.find_related(User).one(c).await.unwrap(), Some(user));
}

/// CC7: the constants of a module can be imported together, and other names stay what they are.
#[test]
fn constants_are_imported() {
    use item::*;
    let own = Item::find(Count.gt(1)).order_by_asc(Id);
    let long = Item::find(item::Count.gt(1)).order_by_asc(item::Id);
    assert_eq!(sql(own), sql(long));
    assert_eq!(Some(1).ok_or(0), Ok::<_, i32>(1));
}
