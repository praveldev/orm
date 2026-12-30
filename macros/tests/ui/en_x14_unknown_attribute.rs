//! EN-X14: attributes that do not exist, on the key and beside other derives.

use pravel_orm::prelude::*;

/// Has a typing error at its only key.
#[entity("users")]
struct User {
    #[primary_ky]
    id: i64,
}

/// Has one beside an attribute of a derive.
#[entity("teams")]
#[derive(serde::Serialize)]
struct Team {
    #[primary_key]
    id: i64,
    #[uniqe]
    #[serde(rename = "title")]
    name: String,
}

/// Does nothing.
fn main() {}
