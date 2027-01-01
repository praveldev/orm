//! The row as JSON: what `#[entity]` leaves to `#[pravel::interface]`, to `#[dto]` or to the user.

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::{
    Attribute, Field, ItemStruct, Meta, Path, Token, parse_quote, punctuated::Punctuated,
    spanned::Spanned,
};

use crate::{
    errors::Errors,
    parse::{arguments_of, mentions},
};

/// The attributes of fields that `#[pravel::interface]` reads.
pub const OF_INTERFACE: [&str; 4] = ["exclude", "expose", "flatten", "default"];

/// Who decides how the row is written as JSON.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    /// This macro: the row can be an answer.
    Entity,
    /// Nobody: `#[exclude]` is on the struct.
    Excluded,
    /// A `#[dto]` or an `#[interface]` on the same struct.
    Other,
}

/// How the row is written as JSON.
pub struct Json {
    owner: Owner,
    /// The word `camel_case`.
    camel_case: Option<Ident>,
}

impl Json {
    /// Reads what the struct and its fields say, and removes `#[exclude]` from the struct. `camel_case` is the word in
    /// the brackets of `#[entity]`.
    pub fn read(row: &mut ItemStruct, camel_case: Option<Ident>, errors: &mut Errors) -> Self {
        let mut owner = Owner::Entity;
        if row.attrs.iter().any(decides) {
            owner = Owner::Other;
        }
        row.attrs.retain(|attribute| {
            if !attribute.path().is_ident("exclude") {
                return true;
            }
            if !matches!(attribute.meta, Meta::Path(_)) {
                errors.push(arguments_of(&attribute.meta), "`#[exclude]` takes no arguments");
            }
            if owner == Owner::Other {
                let message = "`#[dto]` and `#[interface]` write the row as JSON: remove them, or `#[exclude]` here";
                errors.push(attribute, message);
            } else {
                owner = Owner::Excluded;
            }
            false
        });
        if owner == Owner::Excluded
            && let Some(word) = derived(&row.attrs, "Serialize")
        {
            // It would write every field. An `impl Serialize` by hand is a decision, and stays.
            let message = "the row would still be written as JSON: remove `Serialize` from the derive, or \
                           `#[exclude]` from the struct";
            errors.push(word, message);
        }
        if let Some(word) = &camel_case {
            match owner {
                Owner::Entity => {}
                Owner::Excluded => {
                    let message = "no field of this row is written: remove `camel_case`, or `#[exclude]` on the struct";
                    errors.push(word, message);
                }
                Owner::Other => {
                    let message = "`#[dto]` and `#[interface]` decide about the JSON: write `camel_case` there";
                    errors.push(word, message);
                }
            }
        }
        for attribute in row.fields.iter().flat_map(|field| &field.attrs) {
            let find = |name: &&&str| attribute.path().is_ident(name);
            let Some(name) = OF_INTERFACE.iter().find(find) else {
                continue;
            };
            match (owner, *name) {
                (Owner::Other, _) => {}
                (_, "default") => {
                    let message = "for the default of the column, write `#[column(default = ..)]`";
                    errors.push(attribute, message);
                }
                (Owner::Entity, _) => {}
                (Owner::Excluded, "exclude") => {
                    let message = "no field of this row is written: remove `#[exclude]` here or on the struct";
                    errors.push(attribute, message);
                }
                (Owner::Excluded, name) => {
                    let message = format!(
                        "no field of this row is written: remove `#[{name}]` here or `#[exclude]` on the struct"
                    );
                    errors.push(attribute, message);
                }
            }
        }
        Self { owner, camel_case }
    }

    /// Tells whether this macro asks for a schema. A `derive(JsonSchema)` of the user writes its own.
    pub fn writes_schema(&self, attributes: &[Attribute], with_openapi: bool) -> bool {
        with_openapi && self.owner == Owner::Entity && !derives(attributes, "JsonSchema")
    }

    /// Returns the attribute that derives what the user has not derived. `attributes` are those of the struct.
    pub fn attribute(&self, attributes: &[Attribute], with_openapi: bool) -> Option<Attribute> {
        let word = self.camel_case.as_ref().map(|word| quote!(, #word));
        let schema = self
            .writes_schema(attributes, with_openapi)
            .then(|| quote!(, schemars = ::pravel_orm::__private::schemars));
        (self.owner == Owner::Entity)
            .then(|| parse_quote!(#[::pravel::interface(response #word #schema)]))
    }

    /// Writes one check for each field that is written: that its type can be. They are for their message, and stand
    /// above the row, so that it comes before that of serde. There is none when the user derives `Serialize` or tells
    /// serde how to write the field.
    pub fn checks(&self, row: &ItemStruct) -> TokenStream {
        let by_user = row.attrs.iter().any(|one| names(one, "serde", &["into"]));
        if self.owner != Owner::Entity || by_user || derives(&row.attrs, "Serialize") {
            return TokenStream::new();
        }
        let fields = row.fields.iter().filter(|field| is_checked(field));
        let checks = fields.map(|field| {
            let conditions = field.attrs.iter().filter(|one| one.path().is_ident("cfg"));
            let ty = &field.ty;
            let span = Span::mixed_site().located_at(ty.span());
            quote_spanned! {span=>
                #(#conditions)*
                const _: fn() = ::pravel_orm::__private::written_as_json::<#ty>;
            }
        });
        checks.collect()
    }
}

/// Tells whether the type of a field has to be one that serde writes.
fn is_checked(field: &Field) -> bool {
    const OWN: [&str; 4] = ["skip", "skip_serializing", "serialize_with", "with"];
    !field.attrs.iter().any(|attribute| {
        attribute.path().is_ident("exclude")
            || names(attribute, "serde", &OWN)
            || names(attribute, "cfg_attr", &["serde", "cfg", "cfg_attr"])
    })
}

/// Tells whether an attribute is `#[attribute(..)]` with one of `words` in its brackets.
fn names(attribute: &Attribute, name: &str, words: &[&str]) -> bool {
    attribute.path().is_ident(name) && words.iter().any(|word| mentions(attribute, word))
}

/// Tells whether an attribute of the struct decides about the JSON: a `#[dto]` or an `#[interface]` below `#[entity]`,
/// or the path of serde that one above it has left.
fn decides(attribute: &Attribute) -> bool {
    let last = attribute.path().segments.last();
    if last.is_some_and(|last| last.ident == "dto" || last.ident == "interface") {
        return true;
    }
    names(attribute, "serde", &["crate"])
        && arguments_of(&attribute.meta)
            .to_token_stream()
            .to_string()
            .contains("::__private::serde\"")
}

/// Tells whether the user derives the trait `name`.
fn derives(attributes: &[Attribute], name: &str) -> bool {
    derived(attributes, name).is_some()
}

/// Returns the name of the trait `name` in a `#[derive(..)]` of the user. rustc has resolved each `#[cfg_attr]` of the struct
/// before.
fn derived(attributes: &[Attribute], name: &str) -> Option<Ident> {
    let derives = attributes
        .iter()
        .filter(|attribute| attribute.path().is_ident("derive"));
    let paths = derives.flat_map(|attribute| {
        let paths = attribute.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated);
        paths.unwrap_or_default()
    });
    let mut paths = paths.filter(|path| name == "JsonSchema" || can_be_of_serde(path));
    paths.find_map(|path| {
        let last = path.segments.last().map(|last| last.ident.clone());
        last.filter(|last| last == name)
    })
}

/// Tells whether the path of a derive can lead to serde: other crates, such as rkyv, have a `Serialize` too.
fn can_be_of_serde(path: &Path) -> bool {
    let first = path.segments.first().map(|first| first.ident.to_string());
    path.segments.len() == 1
        || matches!(first.as_deref(), Some("serde" | "serde_derive" | "pravel"))
}
