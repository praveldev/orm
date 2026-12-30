//! Adds the `&self` that a method leaves out, as `#[injectable]` does.
//!
//! A copy of what `#[repository]` needs of `crates/macros/src/receiver.rs` in the repository `pravel`, because the crates
//! of the framework offer no macro for it. Make a fix in both.

use proc_macro2::{Delimiter, Span, TokenStream, TokenTree};
use quote::ToTokens;
use syn::{ImplItemFn, parse_quote_spanned};

/// Adds `&self` to a method that has no receiver and uses `self`.
pub fn add_receiver(method: &mut ImplItemFn) {
    if method.sig.receiver().is_none() && needs_receiver(method) {
        let span = receiver_span(method.sig.paren_token.span.open());
        let receiver = parse_quote_spanned!(span=> &self);
        method.sig.inputs.insert(0, receiver);
    }
}

/// Returns the span of an added receiver: the place after the parenthesis `open`, where the user would write it, so
/// that the changes rustc proposes make sense. `self` in the body must find it, so it resolves as the user's tokens.
fn receiver_span(open: Span) -> Span {
    let place = if proc_macro::is_available() {
        open.unwrap().end().into()
    } else {
        open
    };
    Span::call_site().located_at(place)
}

/// Tells whether the attributes or the body of a method use `self`.
fn needs_receiver(method: &ImplItemFn) -> bool {
    let mut attributes = method.attrs.iter();
    attributes.any(|attribute| uses_self(attribute.meta.to_token_stream(), false))
        || uses_self(method.block.to_token_stream(), false)
}

/// Tells whether tokens use the value `self`. A path such as `self::hash` does not.
fn uses_self(tokens: TokenStream, at_start: bool) -> bool {
    contains(tokens, at_start, &|word, rest| {
        word == "self"
            && !matches!(rest.first(), Some(TokenTree::Punct(colon)) if colon.as_char() == ':')
    })
}

/// Tells whether `is_match` holds for a word of a method, given the tokens behind it. The items nested in the body are
/// left out, because they cannot reach its `self`. `at_start` tells whether a statement, and so an item, can start at
/// the first token.
fn contains(
    tokens: TokenStream,
    mut at_start: bool,
    is_match: &impl Fn(&str, &[TokenTree]) -> bool,
) -> bool {
    let mut tokens = tokens.into_iter().peekable();
    let mut after_hash = false;
    while let Some(token) = tokens.next() {
        let is_attribute = std::mem::take(&mut after_hash);
        let word = match token {
            TokenTree::Group(group) => {
                let delimiter = group.delimiter();
                let is_braced = delimiter == Delimiter::Brace;
                // A fragment of `macro_rules!`, such as `$item`, is where its tokens would be.
                let is_fragment = delimiter == Delimiter::None;
                if contains(
                    group.stream(),
                    is_braced || (is_fragment && at_start),
                    is_match,
                ) {
                    return true;
                }
                at_start = is_braced || (at_start && (is_attribute || is_fragment));
                continue;
            }
            TokenTree::Punct(mark) => {
                if mark.as_char() == '-' && tokens.next_if(|next| is_mark(next, '>')).is_some() {
                    // The braces after `|| -> Self` are the body of the closure.
                    tokens.next_if(|next| is_mark(next, '&'));
                    tokens.next_if(|next| matches!(next, TokenTree::Ident(word) if word == "Self"));
                }
                after_hash = mark.as_char() == '#';
                at_start = mark.as_char() == ';' || (at_start && after_hash);
                continue;
            }
            TokenTree::Ident(word) => word.to_string(),
            TokenTree::Literal(_) => {
                at_start = false;
                continue;
            }
        };
        let next = tokens.peek();
        let is_item = match word.as_str() {
            // A type `fn(u8)` is not an item.
            "fn" => matches!(next, Some(TokenTree::Ident(_))),
            // A macro may use these words for something else: `tag!(use href = self.name())`.
            "use" | "impl" | "trait" | "mod" | "macro_rules" => at_start,
            "pub" => {
                tokens.next_if(|next| is_group(next, Delimiter::Parenthesis));
                continue;
            }
            "unsafe" => continue,
            _ if is_match(&word, &tokens.clone().take(4).collect::<Vec<_>>()) => return true,
            _ => false,
        };
        if is_item {
            // `use a::{self, B};` ends at the semicolon, the others at their braces.
            let ends = |token: &TokenTree| {
                matches!(token, TokenTree::Punct(end) if end.as_char() == ';')
                    || (word != "use" && is_group(token, Delimiter::Brace))
            };
            tokens.by_ref().find(ends);
        }
        at_start = is_item;
    }
    false
}

/// Tells whether a token is this punctuation mark.
fn is_mark(token: &TokenTree, mark: char) -> bool {
    matches!(token, TokenTree::Punct(found) if found.as_char() == mark)
}

/// Tells whether a token is a group with these delimiters.
fn is_group(token: &TokenTree, delimiter: Delimiter) -> bool {
    matches!(token, TokenTree::Group(group) if group.delimiter() == delimiter)
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::*;

    /// SF3: closures, `async` blocks, nested blocks and macro calls use the `self` of the method.
    #[test]
    fn uses() {
        for body in [
            quote!({ self.a }),
            quote!({ list.map(|x| self.b(x)) }),
            quote!({ async move { self.a }.await }),
            quote!({
                if x {
                    { self }
                }
            }),
            quote!({ format!("{}", self.name) }),
            quote!({
                use a::{self, B};
                self.a
            }),
            quote!({
                fn g() {}
                let f: fn(u8) = g;
                self.f(f)
            }),
            quote!({
                pub(crate) struct A;
                impl A {
                    fn x(&self) {}
                }
                A { b: self }
            }),
        ] {
            assert!(uses_self(body.clone(), false), "{body}");
        }
    }

    /// SF4: paths, imports, visibilities, nested items, `Self` and text do not.
    #[test]
    fn no_uses() {
        for body in [
            quote!({
                self::f();
                crate::g(self::X)
            }),
            quote!({
                use self::b;
                use std::fmt::{self, Write};
            }),
            quote!({
                pub(self) struct A;
                pub(in self::b) struct B;
            }),
            quote!({
                fn g(self) -> u8 {
                    self.a
                }
            }),
            quote!({
                impl<T> A<T> {
                    fn x(&self) {
                        self.y()
                    }
                }
            }),
            quote!({
                trait B {
                    fn x(&self);
                }
                mod c {
                    use self::d;
                }
            }),
            quote!({
                macro_rules! m {
                    ($x:expr) => {
                        self.a
                    };
                }
            }),
            quote!({ Self::f(Self { a }) }),
            quote!({ format!("{self}") }),
        ] {
            assert!(!uses_self(body.clone(), false), "{body}");
        }
    }

    /// SF3: an attribute of the method may use `self` too.
    #[test]
    fn attributes() {
        for (method, expected) in [
            (
                quote!(
                    #[instrument(fields(id = self.id()))]
                    fn a() {}
                ),
                true,
            ),
            (
                quote!(
                    #[instrument(skip(self))]
                    fn a() {}
                ),
                true,
            ),
            (
                quote!(
                    #[use_guards(self::Guard)]
                    fn a() {}
                ),
                false,
            ),
            (
                quote!(
                    /** Uses self. */
                    fn a() {}
                ),
                false,
            ),
        ] {
            let method: ImplItemFn = syn::parse_quote!(#method);
            assert_eq!(
                needs_receiver(&method),
                expected,
                "{}",
                method.to_token_stream()
            );
        }
    }
}
