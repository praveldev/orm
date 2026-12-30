//! EN-X22: two tables that refer to each other, without `related = false` on one of them.

use pravel_orm::prelude::*;

/// Has a favourite team.
#[entity("users")]
struct User {
    #[primary_key]
    id: i64,
    #[belongs_to(Team)]
    team_id: i64,
}

/// Has a leader.
#[entity("teams")]
struct Team {
    #[primary_key]
    id: i64,
    #[belongs_to(User)]
    leader_id: i64,
}

/// Does nothing.
fn main() {}
