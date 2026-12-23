//! The posts, each written by one user. Imported by hand, without the prelude.

use pravel_orm::sea_orm::{self, entity::prelude::*};

/// Whether readers see a post.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::N(16))")]
pub enum Status {
    /// Only the author sees it.
    #[sea_orm(string_value = "draft")]
    Draft,
    /// Everyone sees it.
    #[sea_orm(string_value = "published")]
    Published,
}

/// One post.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "posts")]
pub struct Model {
    /// The key, chosen by the database.
    #[sea_orm(primary_key)]
    pub id: i64,
    /// The author, a foreign key.
    pub user_id: i64,
    /// The title.
    pub title: String,
    /// Whether readers see it.
    pub status: Status,
}

/// The relations of a post.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The author of the post.
    #[sea_orm(
        belongs_to = "super::user::Entity",
        from = "Column::UserId",
        to = "super::user::Column::Id"
    )]
    User,
}

impl Related<super::user::Entity> for Entity {
    /// Returns the way from a post to its author.
    fn to() -> RelationDef {
        Relation::User.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
