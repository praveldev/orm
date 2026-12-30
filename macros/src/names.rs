//! The names that the macro derives from those of the user, and paths seen from one module deeper.

use proc_macro2::{Group, Ident, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::{Item, Visibility, ext::IdentExt, parse_quote};

/// Returns a name in snake case by the two rules of TypeORM: `ABc` is `a_bc`, and `aC` is `a_c`.
pub fn snake(name: &str) -> String {
    let mut output = String::new();
    let mut previous = '_';
    let mut rest = name.chars().peekable();
    while let Some(letter) = rest.next() {
        let word_ended = previous.is_ascii_lowercase() || previous.is_ascii_digit();
        let word_begins =
            previous.is_ascii_uppercase() && rest.peek().is_some_and(char::is_ascii_lowercase);
        if letter.is_ascii_uppercase() && (word_ended || word_begins) {
            output.push('_');
        }
        output.extend(letter.to_lowercase());
        previous = letter;
    }
    output
}

/// Returns the name of the module beside the struct `name`.
pub fn module(name: &Ident) -> Ident {
    let text = snake(&name.unraw().to_string());
    match text.as_str() {
        "crate" | "self" | "super" => Ident::new(&format!("{text}_"), name.span()),
        // `syn` does not know this keyword of the edition 2024.
        "gen" => Ident::new_raw(&text, name.span()),
        _ if syn::parse_str::<Ident>(&text).is_err() => Ident::new_raw(&text, name.span()),
        _ => Ident::new(&text, name.span()),
    }
}

/// Returns `name` in upper camel case, as SeaORM names the variants of `Column`.
fn camel(name: &str) -> String {
    let mut output = String::new();
    for part in name.split('_') {
        let mut letters = part.chars();
        output.extend(letters.next().into_iter().flat_map(char::to_uppercase));
        output.push_str(letters.as_str());
    }
    if output == "Self" {
        output.push('_');
    }
    output
}

/// Returns the variant that `name` stands for, or `None` when that is not a name in Rust, as for `_2fa`.
fn variant(name: &str, field: &Ident) -> Option<Ident> {
    let mut variant = syn::parse_str::<Ident>(&camel(name)).ok()?;
    variant.set_span(field.span());
    Some(variant)
}

/// Returns the variant of `Column` for a field, or `None` when SeaORM cannot name it.
pub fn column(field: &Ident) -> Option<Ident> {
    variant(&field.unraw().to_string(), field)
}

/// Returns the variant of `Relation` for a field: its name without a final `_id`, unless nothing is left.
pub fn relation(field: &Ident) -> Option<Ident> {
    let name = field.unraw().to_string();
    let short = name.strip_suffix("_id").unwrap_or(&name);
    variant(short, field).or_else(|| column(field))
}

/// Moves the paths in `tokens` one module deeper: `self::A` becomes `super::A`, and `super::A` becomes
/// `super::super::A`.
pub fn deeper(tokens: TokenStream) -> TokenStream {
    let mut output = TokenStream::new();
    let mut colons = 0;
    for token in tokens {
        // Behind `::` a path goes on.
        let begins = colons < 2;
        colons = match &token {
            TokenTree::Punct(punct) if punct.as_char() == ':' => colons + 1,
            _ => 0,
        };
        output.extend(match token {
            TokenTree::Ident(name) if begins && name == "self" => {
                quote_spanned!(name.span()=> super)
            }
            TokenTree::Ident(name) if begins && name == "super" => {
                quote_spanned!(name.span()=> super::super)
            }
            TokenTree::Group(group) => {
                let mut moved = Group::new(group.delimiter(), deeper(group.stream()));
                moved.set_span(group.span());
                moved.into_token_stream()
            }
            token => token.into(),
        });
    }
    output
}

/// Returns the visibility that means the same one module deeper.
pub fn deeper_visibility(visibility: &Visibility) -> Visibility {
    match visibility {
        Visibility::Inherited => parse_quote!(pub(super)),
        Visibility::Restricted(place) if !place.path.is_ident("crate") => {
            let path = deeper(place.path.to_token_stream());
            let within = (path.to_string() != "super").then(|| quote!(in));
            parse_quote!(pub(#within #path))
        }
        other => other.clone(),
    }
}

/// Returns the name of an item, or the item when it has none.
pub fn name_of(item: &Item) -> TokenStream {
    match item {
        Item::Const(item) => item.ident.to_token_stream(),
        Item::Enum(item) => item.ident.to_token_stream(),
        Item::Fn(item) => item.sig.ident.to_token_stream(),
        Item::Mod(item) => item.ident.to_token_stream(),
        Item::Struct(item) => item.ident.to_token_stream(),
        Item::Trait(item) => item.ident.to_token_stream(),
        Item::Type(item) => item.ident.to_token_stream(),
        Item::Union(item) => item.ident.to_token_stream(),
        item => item.to_token_stream(),
    }
}
