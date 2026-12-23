//! The tags, in the dense format of SeaORM.

use pravel_orm::prelude::*;

/// One tag.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "tags")]
pub struct Model {
    /// The key, chosen by the database.
    #[sea_orm(primary_key)]
    pub id: i64,
    /// The text of the tag.
    pub label: String,
}

impl ActiveModelBehavior for ActiveModel {}
