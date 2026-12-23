//! The users, who write posts. Imported with the prelude.

use pravel_orm::prelude::*;

/// One user.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "users")]
pub struct Model {
    /// The key, chosen by the database.
    #[sea_orm(primary_key)]
    pub id: i64,
    /// The name.
    pub name: String,
}

/// The relations of a user.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The posts of the user.
    #[sea_orm(has_many = "super::post::Entity")]
    Post,
}

impl Related<super::post::Entity> for Entity {
    /// Returns the way from a user to their posts.
    fn to() -> RelationDef {
        Relation::Post.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
