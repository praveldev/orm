//! EJ1 with the feature `openapi`: a column of every type has a schema, and the component is named as the struct.

#![cfg(all(
    feature = "openapi",
    feature = "with-chrono",
    feature = "with-uuid",
    feature = "with-rust_decimal",
    feature = "with-bigdecimal"
))]
// Clippy allows `unwrap` in test functions only, not in the helpers they share.
#![allow(clippy::unwrap_used)]

use pravel_orm::prelude::*;

/// A row with a column of every type.
#[entity("everything")]
struct Everything {
    #[primary_key]
    id: i64,
    flag: bool,
    tiny: i8,
    small: i16,
    medium: i32,
    unsigned: u64,
    single: f32,
    double: f64,
    text: String,
    bytes: Vec<u8>,
    date: ChronoDate,
    time: ChronoTime,
    naive: ChronoDateTime,
    utc: ChronoDateTimeUtc,
    offset: ChronoDateTimeWithTimeZone,
    uuid: Uuid,
    decimal: Decimal,
    big: BigDecimal,
    json: Json,
    maybe: Option<i64>,
    #[exclude]
    hidden: String,
}

/// Every column but the excluded one is in the schema, under the name of the struct.
#[test]
fn every_column_has_a_schema() {
    let mut generator = pravel_orm::__private::schemars::SchemaGenerator::default();
    generator.subschema_for::<Everything>();
    let schema = generator.definitions().get("Everything").unwrap();
    let properties = schema.get("properties").unwrap().as_object().unwrap();
    assert_eq!(properties.len(), 20);
    assert!(!properties.contains_key("hidden"));
}
