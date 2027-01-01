//! Unit tests of the row as JSON (section 14 of the spec) on token streams.

use proc_macro2::TokenStream;
use quote::quote;

use crate::expand::expand;

/// Returns the text of tokens without spaces.
fn text(tokens: TokenStream) -> String {
    tokens.to_string().split_whitespace().collect()
}

/// Returns the attribute `#[pravel::interface]` in an expansion, if there is one.
fn interface(output: &str) -> Option<&str> {
    let start = output.find("#[::pravel::interface(")?;
    output.get(start..)?.split(']').next()
}

/// Expands a struct with these attributes and arguments.
fn row(arguments: TokenStream, attributes: TokenStream, with_openapi: bool) -> String {
    let item = quote!(#attributes struct User { #[primary_key] id: i64, name: String });
    text(expand(arguments, item, with_openapi))
}

/// EJ2: the attribute and the checks stand above the row, and the attributes of the fields stay for it.
#[test]
fn the_row_is_left_to_the_interface() {
    let item = quote! {
        /// One user.
        pub struct User {
            #[primary_key]
            pub id: i64,
            #[expose(name = "label")]
            #[cfg(unix)]
            pub name: self::Name,
            #[exclude]
            pub password_hash: PasswordHash,
            #[flatten]
            #[serde(default)]
            pub rest: Json,
        }
    };
    let output = text(expand(quote!("users", hooks, camel_case), item, true));
    let expected = quote! {
        const _: fn() = ::pravel_orm::__private::written_as_json::<i64>;
        #[cfg(unix)]
        const _: fn() = ::pravel_orm::__private::written_as_json::<super::Name>;
        const _: fn() = ::pravel_orm::__private::written_as_json::<Json>;
        /// One user.
        #[::pravel::interface(response, camel_case, schemars = ::pravel_orm::__private::schemars)]
        #[derive(Clone, Debug, PartialEq, sea_orm::DeriveEntityModel)]
        #[sea_orm(table_name = "users")]
        #[schemars(rename = "User")]
        pub struct Model {
            #[sea_orm(primary_key)]
            pub id: i64,
            #[expose(name = "label")]
            #[cfg(unix)]
            pub name: super::Name,
            #[exclude]
            pub password_hash: PasswordHash,
            #[flatten]
            #[serde(default)]
            pub rest: Json,
        }
    };
    assert!(output.contains(&text(expected)), "{output}");
}

/// EJ1: without the feature, nothing names schemars.
#[test]
fn a_schema_needs_the_feature() {
    let output = row(quote!("users"), quote!(), false);
    assert_eq!(interface(&output), Some("#[::pravel::interface(response)"));
    assert!(!output.contains("schemars"), "{output}");
}

/// EJ4 and EJ8: nothing is written for a row that is excluded, and for one with a `#[dto]` or an `#[interface]`, below
/// or above.
#[test]
fn others_decide() {
    for attributes in [
        quote!(#[exclude]),
        quote!(#[dto(request, response)]),
        quote!(#[::pravel_validation::dto]),
        quote!(#[interface]),
        quote!(#[serde(crate = "::pravel::__private::serde", rename_all = "camelCase")]),
        quote!(#[serde(crate = "::pravel_validation::__private::serde")]),
    ] {
        let output = row(quote!("users"), attributes.clone(), true);
        assert_eq!(interface(&output), None, "{attributes}");
        for word in ["written_as_json", "schemars", "exclude"] {
            assert!(!output.contains(word), "{attributes}: {output}");
        }
    }
    // The serde of the user is not that of the macros.
    let output = row(quote!("users"), quote!(#[serde(crate = "serde")]), false);
    assert!(interface(&output).is_some(), "{output}");
}

/// EJ4: a derive of `Serialize` would write every field of an excluded row, however it is written. A schema shows no
/// value and stays.
#[test]
fn an_excluded_row_is_not_derived() {
    let message = "the row would still be written as JSON: remove `Serialize`";
    for attributes in [
        quote!(#[exclude] #[derive(Serialize)]),
        quote!(#[derive(Eq, serde::Serialize)] #[exclude]),
        quote!(#[exclude] #[derive(Eq)] #[derive(::pravel::serde::Serialize, Hash)]),
    ] {
        let output = expand(
            quote!("users"),
            quote!(#attributes struct User { #[primary_key] id: i64 }),
            false,
        );
        let output = output.to_string();
        assert_eq!(output.matches(message).count(), 1, "{attributes}: {output}");
    }
    let schema = quote!(#[exclude] #[derive(Deserialize, JsonSchema, rkyv::Serialize)]);
    let output = row(quote!("users"), schema, true);
    assert!(!output.contains("compile_error"), "{output}");
}

/// EJ7: what the user derives is not written again, and its types are not checked.
#[test]
fn derives_of_the_user_stay() {
    let schema = "schemars=::pravel_orm::__private::schemars";
    for (derive, has_schema, is_checked) in [
        (quote!(#[derive(Eq)]), true, true),
        (quote!(#[derive(Serialize)]), true, false),
        (quote!(#[derive(schemars::JsonSchema)]), false, true),
        (
            quote!(#[derive(serde::Serialize, JsonSchema)]),
            false,
            false,
        ),
    ] {
        let output = row(quote!("users"), derive.clone(), true);
        let attribute = interface(&output).unwrap();
        assert_eq!(attribute.contains(schema), has_schema, "{derive}");
        assert_eq!(output.contains("written_as_json"), is_checked, "{derive}");
        assert_eq!(output.matches("rename=\"User\"").count(), 1, "{derive}");
    }
}

/// No type is checked that serde does not write, or may not.
#[test]
fn fields_that_serde_does_not_write_are_not_checked() {
    for attribute in [
        quote!(#[exclude]),
        quote!(#[serde(skip)]),
        quote!(#[serde(rename = "a", skip_serializing)]),
        quote!(#[serde(with = "crate::cents")]),
        quote!(#[serde(serialize_with = "write")]),
        quote!(#[cfg_attr(unix, serde(skip))]),
        quote!(#[cfg_attr(unix, cfg(test))]),
    ] {
        let item = quote!(struct User { #[primary_key] id: i64, #attribute hash: Hash });
        let output = text(expand(quote!("users"), item, false));
        assert_eq!(output.matches("written_as_json").count(), 1, "{attribute}");
    }
    let output = row(quote!("users"), quote!(#[serde(into = "Public")]), false);
    assert!(!output.contains("written_as_json"), "{output}");
}

/// EJ4 to EJ6 and EJ8: words and attributes without an effect are errors, and the struct stays without them.
#[test]
fn contradictions_are_reported() {
    let cases = [
        (quote!("users", camel_case), quote!(#[exclude]), quote!()),
        (
            quote!("users", camel_case),
            quote!(#[dto(response)]),
            quote!(),
        ),
        (
            quote!("users"),
            quote!(#[exclude] #[dto(response)]),
            quote!(),
        ),
        (quote!("users"), quote!(#[exclude(name)]), quote!()),
        (quote!("users"), quote!(#[exclude]), quote!(#[exclude])),
        (
            quote!("users"),
            quote!(#[exclude]),
            quote!(#[expose(name = "a")]),
        ),
        (quote!("users"), quote!(#[exclude]), quote!(#[flatten])),
        (quote!("users"), quote!(), quote!(#[default(1)])),
        (quote!("users"), quote!(#[exclude]), quote!(#[default])),
    ];
    for (arguments, on_struct, on_field) in cases {
        let label = format!("{arguments} {on_struct} {on_field}");
        let item = quote!(#on_struct struct User { #[primary_key] #on_field id: i64 });
        let output = text(expand(arguments, item, false));
        assert_eq!(output.matches("compile_error").count(), 1, "{label}");
        assert!(output.ends_with("structUser{id:i64}"), "{label}: {output}");
    }
    // `#[dto]` reads it from a body.
    let item = quote!(
        #[dto]
        struct User {
            #[primary_key]
            #[default]
            id: i64,
        }
    );
    let output = text(expand(quote!("users"), item, false));
    assert!(!output.contains("compile_error"), "{output}");
}
