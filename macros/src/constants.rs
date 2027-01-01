//! The constants of the generated module: `user::Name` for `user::Column::Name`.

use proc_macro2::{Ident, TokenStream, TokenTree};
use quote::{ToTokens, quote_spanned};
use syn::{Attribute, LitStr, Meta, Token, Visibility, ext::IdentExt, punctuated::Punctuated};

use crate::{
    column::split,
    parse::{arguments_of, contains},
};

/// The names that have another meaning as a value: the entity, the row, whose alias `User` would import the constant
/// too, and what the derives of SeaORM write without a path.
const TAKEN: [&str; 6] = ["Entity", "Model", "Some", "None", "Ok", "Err"];

/// The constant for one column.
pub struct Constant {
    /// The field.
    field: Ident,
    /// Its variant of `Column`, which is also the name of the constant.
    variant: Ident,
    /// The `#[cfg(..)]` of the field.
    conditions: Vec<Attribute>,
}

impl Constant {
    /// Returns the constant for a field with these attributes, whose variant is `variant` unless SeaORM is told
    /// another. `None` when the field is no column, when the constant would hide another value, and when a
    /// `#[cfg_attr]` decides about the name or the column.
    pub fn read(field: &Ident, variant: &Ident, attributes: &[Attribute]) -> Option<Self> {
        let mut variant = variant.clone();
        for attribute in attributes {
            if attribute.path().is_ident("cfg_attr") && decides(&attribute.meta) {
                return None;
            }
            if !attribute.path().is_ident("sea_orm") {
                continue;
            }
            for part in split(arguments_of(&attribute.meta)) {
                match part.as_slice() {
                    [TokenTree::Ident(word), ..] if word == "ignore" => return None,
                    [TokenTree::Ident(word), _, value @ ..] if word == "enum_name" => {
                        // SeaORM reports one that is no name.
                        let value: TokenStream = value.iter().cloned().collect();
                        let name = syn::parse2::<LitStr>(value).ok()?.value();
                        variant = syn::parse_str(&name).ok()?;
                        variant.set_span(field.span());
                    }
                    _ => {}
                }
            }
        }
        let name = variant.to_string();
        // A constant called `id` would be a pattern that every parameter and variable of this name is compared with.
        let is_variable = name.starts_with(|first: char| first == '_' || first.is_lowercase());
        if is_variable || TAKEN.contains(&name.as_str()) {
            return None;
        }
        let conditions = attributes
            .iter()
            .filter(|attribute| attribute.path().is_ident("cfg"));
        Some(Self {
            field: field.clone(),
            variant,
            conditions: conditions.cloned().collect(),
        })
    }

    /// Writes the constant with the visibility of the items of the module.
    pub fn write(&self, visibility: &Visibility) -> TokenStream {
        let Self {
            field,
            variant,
            conditions,
        } = self;
        let about = format!(" The column `{}`.", field.unraw());
        let span = field.span();
        // The compiler shows a constant from its visibility on: at the field, and not at the whole `#[entity]`.
        let visibility = visibility.to_token_stream().into_iter().map(|mut token| {
            token.set_span(span);
            token
        });
        let visibility: TokenStream = visibility.collect();
        quote_spanned! {span=>
            #(#conditions)*
            #[doc = #about]
            #[allow(non_upper_case_globals, dead_code)]
            #visibility const #variant: Column = Column::#variant;
        }
    }
}

/// Tells whether a `#[cfg_attr]` can leave out the field, or give its column another name.
fn decides(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let metas = list.parse_args_with(parser).unwrap_or_default();
    // The first one is the condition.
    metas.iter().skip(1).any(|meta| {
        let path = meta.path();
        let arguments = arguments_of(meta);
        path.is_ident("cfg")
            || path.is_ident("cfg_attr") && decides(meta)
            || path.is_ident("sea_orm")
                && (contains(arguments.clone(), "ignore") || contains(arguments, "enum_name"))
    })
}
