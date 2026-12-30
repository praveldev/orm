//! The labels of posts, declared with `#[entity]`.

use super::post::Entity as Post;
use pravel_orm::prelude::*;

/// One label of a post, whose entity is written by hand.
#[entity("labels")]
pub struct Label {
    /// The key, chosen by the database.
    #[primary_key]
    pub id: i64,
    /// The post.
    #[belongs_to(Post)]
    pub post_id: i64,
}
