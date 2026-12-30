//! Entities for the tests of the commands of the schema. Every table begins with `cli_`.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use pravel_orm::Entities;

/// Declares a module with one entity.
macro_rules! entity {
    ($module:ident, $table:literal { $($fields:tt)* } $($relations:tt)*) => {
        /// One entity.
        pub mod $module {
            use pravel_orm::prelude::*;

            /// One row.
            #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
            #[sea_orm(table_name = $table)]
            pub struct Model {
                /// The key.
                #[sea_orm(primary_key)]
                pub id: i64,
                $($fields)*
            }

            $($relations)*

            impl ActiveModelBehavior for ActiveModel {}
        }
    };
}

/// Declares that an entity has no relations.
macro_rules! alone {
    ($module:ident, $table:literal { $($fields:tt)* }) => {
        entity!($module, $table { $($fields)* }
            /// No relations.
            #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
            pub enum Relation {}
        );
    };
}

alone!(author, "cli_authors {x}" {
    /// Unique.
    #[sea_orm(unique)]
    pub name: String,
});

entity!(book, "cli_books" {
    /// Refers to the author.
    #[sea_orm(indexed)]
    pub author_id: i64,
    /// Part of a unique key.
    #[sea_orm(unique_key = "place")]
    pub shelf: i32,
    /// Part of a unique key.
    #[sea_orm(unique_key = "place")]
    pub position: i32,
    /// With a default.
    #[sea_orm(default_value = 7)]
    pub stock: i64,
}
    /// The relation to the author.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {
        /// The author of the book.
        #[sea_orm(
            belongs_to = "super::author::Entity",
            from = "Column::AuthorId",
            to = "super::author::Column::Id",
            on_delete = "Cascade"
        )]
        Author,
    }
);

/// Every type of a column that an entity can have on SQLite.
pub mod every {
    use pravel_orm::prelude::*;

    /// An enum that is stored as text.
    #[derive(Copy, Clone, Debug, PartialEq, EnumIter, DeriveActiveEnum)]
    #[sea_orm(rs_type = "String", db_type = "Enum", enum_name = "cli_mood")]
    pub enum Mood {
        /// One value.
        #[sea_orm(string_value = "good")]
        Good,
    }

    /// One row.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "cli_every")]
    pub struct Model {
        /// The key.
        #[sea_orm(primary_key)]
        pub id: i32,
        /// A column.
        pub tiny: i8,
        /// A column.
        pub small: i16,
        /// A column.
        pub whole: i32,
        /// A column.
        pub big: i64,
        /// A column.
        pub tiny_unsigned: u8,
        /// A column.
        pub small_unsigned: u16,
        /// A column.
        pub unsigned: u32,
        /// A column.
        pub big_unsigned: u64,
        /// A column.
        pub float: f32,
        /// A column.
        pub double: f64,
        /// A column.
        pub flag: bool,
        /// A column.
        pub text: String,
        /// A column.
        #[sea_orm(column_type = "Text")]
        pub long: String,
        /// A column.
        #[sea_orm(column_type = "Char(Some(3))")]
        pub code: String,
        /// A column.
        #[sea_orm(column_type = "String(StringLen::N(40))")]
        pub short: String,
        /// A column.
        pub bytes: Vec<u8>,
        /// A column.
        #[sea_orm(column_type = "Binary(16)")]
        pub fixed: Vec<u8>,
        /// A column.
        #[sea_orm(column_type = "VarBinary(StringLen::N(16))")]
        pub varying: Vec<u8>,
        /// A column.
        pub decimal: Decimal,
        /// A column.
        #[sea_orm(column_type = "Decimal(Some((10, 2)))")]
        pub price: Decimal,
        /// A column.
        #[sea_orm(column_type = "Money(None)")]
        pub money: Decimal,
        /// A column.
        pub date: Date,
        /// A column.
        pub time: Time,
        /// A column.
        pub date_time: DateTime,
        /// A column.
        pub date_time_utc: DateTimeUtc,
        /// A column.
        pub uuid: Uuid,
        /// A column.
        pub json: Json,
        /// A column.
        #[sea_orm(column_type = "JsonBinary")]
        pub binary_json: Json,
        /// A column.
        #[sea_orm(column_type = "Timestamp")]
        pub stamp: DateTime,
        /// A column.
        pub mood: Mood,
        /// An optional column.
        pub maybe: Option<String>,
    }

    /// No relations.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// The books and their authors, the referring one first.
pub fn library(list: Entities) -> Entities {
    list.register(book::Entity).register(author::Entity)
}

/// The books, their authors and every type of a column.
pub fn everything(list: Entities) -> Entities {
    library(list).register(every::Entity)
}
