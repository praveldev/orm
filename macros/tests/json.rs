//! The row as JSON, compiled and run: what `#[entity]` writes, and what it leaves to the derives of the user.

#![deny(warnings, missing_docs, unused_qualifications, clippy::pedantic)]
// Clippy allows `unwrap` in test functions only, and this file has helpers.
#![allow(clippy::unwrap_used)]

use pravel::{
    Value, json,
    serde::{Serialize, Serializer},
};
use pravel_orm::prelude::*;

/// Returns the JSON of a value.
fn written(value: impl Serialize) -> Value {
    json!(value)
}

/// A hash without `Serialize`.
#[derive(Clone, Debug, PartialEq, Eq, DeriveValueType)]
pub struct Hash(pub String);

/// EJ1, EJ3 and EJ5: names, an excluded field without `Serialize`, and a flattened one.
#[entity("users", camel_case, hooks)]
struct User {
    #[primary_key]
    id: i64,
    first_name: String,
    #[expose(name = "surname")]
    last_name: String,
    #[exclude]
    password_hash: Hash,
    #[flatten]
    more_details: Json,
}

impl ActiveModelBehavior for user::ActiveModel {}

/// EJ4: no answer, but for the hand-written one.
#[entity("secrets")]
#[exclude]
struct Secret {
    #[primary_key]
    id: i64,
    hash: Hash,
}

impl Serialize for Secret {
    /// Writes the number only.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(self.id)
    }
}

/// EJ7: the code of 0.2.0, with fields that serde does not write.
#[entity("old_rows")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldRow {
    #[primary_key]
    row_id: i64,
    #[serde(skip_deserializing, default)]
    is_new: bool,
}

/// EJ-P5: rustc resolves a derive under a condition before `#[entity]` runs, whether it holds or not.
#[entity("conditional_rows")]
#[cfg_attr(all(), derive(serde::Serialize))]
#[cfg_attr(any(), derive(serde::Serialize))]
#[cfg_attr(any(), exclude)]
struct ConditionalRow {
    #[primary_key]
    id: i64,
    /// Is left out by the derive of the user too, and needs no `Serialize`.
    #[exclude]
    secret: Hash,
}

/// The same without a derive that holds.
#[entity("other_rows")]
#[cfg_attr(any(), derive(serde::Serialize))]
struct OtherRow {
    #[primary_key]
    id: i64,
    #[serde(skip)]
    #[allow(dead_code)]
    hash: Hash,
    #[serde(serialize_with = "crate::length")]
    other: String,
}

/// Writes the length of a text.
// serde passes a reference to the field.
#[allow(clippy::ptr_arg)]
fn length<S: Serializer>(text: &String, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u64(text.len() as u64)
}

/// EJ8: `#[interface]` decides, also above.
#[entity("both_ways")]
#[pravel::interface(camel_case)]
struct BothWays {
    #[primary_key]
    row_id: i64,
    #[default(5)]
    how_many: i64,
}

/// The same with the attributes in the other order.
#[pravel::interface(response, camel_case)]
#[entity("above_rows")]
struct AboveRow {
    #[primary_key]
    row_id: i64,
    #[exclude]
    #[allow(dead_code)]
    hash: String,
}

/// EJ1, EJ3 to EJ5: the JSON of a row, and the names of its columns.
#[test]
fn rows_are_written() {
    let user = User {
        id: 1,
        first_name: "Ada".to_owned(),
        last_name: "Lovelace".to_owned(),
        password_hash: Hash("secret".to_owned()),
        more_details: json!({ "city": "London" }),
    };
    assert_eq!(
        written(&user),
        json!({ "id": 1, "firstName": "Ada", "surname": "Lovelace", "city": "London" })
    );
    assert_eq!(user.password_hash, Hash("secret".to_owned()));
    let column = |one: user::Column| IdenStatic::as_str(&one).to_owned();
    assert_eq!(
        [user::FirstName, user::LastName, user::PasswordHash].map(column),
        ["first_name", "last_name", "password_hash"]
    );
    let secret = Secret {
        id: 7,
        hash: Hash(String::new()),
    };
    assert_eq!(written(&secret), json!(7));
    assert_eq!(secret.hash.0, "");
}

/// EJ7 and EJ8: derives and macros of the user decide.
#[test]
fn others_decide() {
    let old = OldRow {
        row_id: 1,
        is_new: true,
    };
    assert_eq!(written(&old), json!({ "rowId": 1, "isNew": true }));
    let old: OldRow = pravel::serde_json::from_value(json!({ "rowId": 2 })).unwrap();
    assert!(!old.is_new);
    let conditional = ConditionalRow {
        id: 1,
        secret: Hash("abc".to_owned()),
    };
    assert_eq!(written(&conditional), json!({ "id": 1 }));
    assert_eq!(conditional.secret.0, "abc");
    let other = OtherRow {
        id: 1,
        hash: Hash(String::new()),
        other: "abc".to_owned(),
    };
    assert_eq!(written(other), json!({ "id": 1, "other": 3 }));
    let both: BothWays = pravel::serde_json::from_value(json!({ "rowId": 2 })).unwrap();
    assert_eq!(written(both), json!({ "rowId": 2, "howMany": 5 }));
    let above = AboveRow {
        row_id: 3,
        hash: String::new(),
    };
    assert_eq!(written(above), json!({ "rowId": 3 }));
}
