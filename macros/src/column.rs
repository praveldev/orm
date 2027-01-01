//! Reads `#[column(..)]` on a field, and writes its settings as those of SeaORM.

use proc_macro2::{Delimiter, Ident, Literal, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::{Attribute, Expr, Lit, LitStr, Meta, Type, ext::IdentExt, spanned::Spanned};

use crate::{
    errors::Errors,
    parse::{arguments_of, inside_option},
};

/// What a part without a name is told.
const PART: &str = "write a setting with its name: `#[column(type = \"text\")]`";

/// What `type` takes.
const TYPES: &str = "the type of the field gives the type of the column. `type` takes `text`, `char(3)`, \
                     `varchar(40)`, `decimal(16, 4)` and `jsonb`; any other is `#[sea_orm(column_type = \"..\")]`";

/// What `default` takes.
const DEFAULTS: &str = "a default is a text, a number, `true` or `false`, or SQL: `now()`, `CURRENT_TIMESTAMP`, \
                        `sql(\"..\")`";

/// What `sql` takes.
const SQL: &str = "`sql` takes a text: `default = sql(\"now() + interval '1 day'\")`";

/// The words of SQL that need no quotes, in any case.
const WORDS: [&str; 3] = ["CURRENT_TIMESTAMP", "CURRENT_DATE", "CURRENT_TIME"];

/// Each setting, and what says the same in `#[sea_orm(..)]`.
const SAME: [(&str, &[&str]); 7] = [
    ("name", &["column_name"]),
    ("type", &["column_type"]),
    ("default", &["default_value", "default_expr"]),
    ("comment", &["comment"]),
    ("index", &["indexed"]),
    ("unique", &["unique_key"]),
    ("renamed_from", &["renamed_from"]),
];

/// A setting of `#[column(..)]`.
pub struct Setting {
    /// Its name, as written.
    name: Ident,
    /// The setting of SeaORM. Empty after an error.
    written: TokenStream,
}

/// What a field holds, as far as its type says so.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// `String`.
    Text,
    /// A whole number.
    Whole,
    /// `f32` or `f64`.
    Float,
    /// `Decimal` or `BigDecimal`.
    Decimal,
    /// `bool`.
    Flag,
    /// `Json`.
    Json,
    /// Another type, which is not checked.
    Other,
}

/// Reads the settings of a `#[column(..)]` on a field of type `ty`, and reports what is wrong with each of them.
pub fn read(meta: &Meta, ty: &Type, errors: &mut Errors) -> Vec<Setting> {
    let mut settings: Vec<Setting> = Vec::new();
    if let Meta::NameValue(setting) = meta {
        errors.push(&setting.value, PART);
        return settings;
    }
    for part in split(arguments_of(meta)) {
        let (name, value) = match part.as_slice() {
            [TokenTree::Ident(name)] => (name, None),
            [TokenTree::Ident(name), TokenTree::Punct(sign), value @ ..]
                if sign.as_char() == '=' =>
            {
                (name, (!value.is_empty()).then_some(value))
            }
            [TokenTree::Ident(name), value @ TokenTree::Group(_)] => {
                (name, Some(std::slice::from_ref(value)))
            }
            _ => {
                errors.push(join(&part), PART);
                continue;
            }
        };
        let word = name.unraw().to_string();
        if settings.iter().any(|other| other.name.unraw() == word) {
            errors.push(name, format!("`{word}` is written twice"));
            continue;
        }
        let written = match word.as_str() {
            "name" => read_text(name, "column_name", value),
            "comment" | "renamed_from" => read_text(name, &word, value),
            "unique" => read_text(name, "unique_key", value),
            "type" => read_type(name, value, ty),
            "default" => read_default(name, value, ty),
            "index" => match value {
                None => Ok(quote_spanned!(name.span()=> indexed)),
                Some(value) => Err(mistake(value, "`index` takes no value")),
            },
            _ => {
                errors.push(name, unknown(&word));
                continue;
            }
        };
        // One with a mistake is still there for `compare` and for a second one of its name.
        settings.push(Setting {
            name: name.clone(),
            written: written.unwrap_or_else(|error| {
                errors.add(error);
                TokenStream::new()
            }),
        });
    }
    settings
}

/// Returns the settings for one `#[sea_orm(..)]`, in the order of the user, or `None` without settings.
pub fn write(settings: &[Setting]) -> Option<TokenStream> {
    let written = settings.iter().map(|setting| &setting.written);
    (!settings.is_empty()).then(|| quote!(#(#written),*))
}

/// Reports what `#[sea_orm(..)]` with the settings `others` says again on the same field, and an index on a column that
/// is `unique`.
pub fn compare(settings: &[Setting], others: &[Ident], unique: bool, errors: &mut Errors) {
    for Setting { name, .. } in settings {
        let word = name.unraw().to_string();
        let same = SAME.iter().find(|(own, _)| *own == word);
        let same = same.map_or(&[][..], |(_, same)| same);
        for other in others {
            let text = other.to_string();
            if !same.contains(&text.as_str()) {
                continue;
            }
            let message = if text == word {
                format!(
                    "`{word}` is in `#[column]` and in `#[sea_orm]`: remove it from `#[sea_orm]`"
                )
            } else {
                format!("`{word}` of `#[column]` and `{text}` say the same: remove `{text}`")
            };
            errors.push(other, message);
        }
        if unique && word == "index" {
            errors.push(name, "a unique column has an index already: remove `index`");
        }
    }
}

/// Returns the names of the settings in every `#[sea_orm(..)]` of a field. One inside `#[cfg_attr]` is not read.
pub fn settings_of_sea_orm(attributes: &[Attribute]) -> Vec<Ident> {
    attributes
        .iter()
        .filter(|attribute| attribute.path().is_ident("sea_orm"))
        .flat_map(|attribute| split(arguments_of(&attribute.meta)))
        .filter_map(|part| match part.into_iter().next() {
            Some(TokenTree::Ident(name)) => Some(name),
            _ => None,
        })
        .collect()
}

/// Splits the arguments of an attribute at their commas. A comma at the end is allowed, and one with nothing before it
/// is a part of its own. What a `macro_rules!` puts in has no brackets that can be seen, and is taken out of them.
pub fn split(arguments: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut parts = Vec::new();
    let mut part = Vec::new();
    for token in arguments {
        let is_comma = matches!(&token, TokenTree::Punct(sign) if sign.as_char() == ',');
        if !is_comma {
            part.extend(flat(token));
        } else if part.is_empty() {
            parts.push(vec![token]);
        } else {
            parts.push(std::mem::take(&mut part));
        }
    }
    if !part.is_empty() {
        parts.push(part);
    }
    parts
}

/// Returns the token, or what is inside of it when it is a group without brackets.
fn flat(token: TokenTree) -> Vec<TokenTree> {
    match token {
        TokenTree::Group(group) if group.delimiter() == Delimiter::None => {
            group.stream().into_iter().flat_map(flat).collect()
        }
        token => vec![token],
    }
}

/// Returns the tokens as a stream.
fn join(tokens: &[TokenTree]) -> TokenStream {
    tokens.iter().cloned().collect()
}

/// Returns an error that points at `tokens`.
fn mistake(tokens: &[TokenTree], message: impl std::fmt::Display) -> syn::Error {
    syn::Error::new_spanned(join(tokens), message)
}

/// Returns the message for a name that is no setting.
fn unknown(name: &str) -> String {
    let here = |own| format!("it is `{own}` here");
    match name {
        "nullable" => {
            "`Option<..>` as the type of the field makes a column nullable: remove `nullable`"
                .into()
        }
        "select" => {
            "a query reads every column. To leave a field out of answers, write `#[exclude]`".into()
        }
        "length" | "precision" | "scale" => {
            "write it in the type: `type = \"varchar(40)\"`, `type = \"decimal(16, 4)\"`".into()
        }
        "enum" => "the type of the field is the enum: derive `DeriveActiveEnum` for it".into(),
        "primary" | "primary_key" => "write `#[primary_key]` on the field".into(),
        "insert" | "update" => "leave the field out of the DTO instead".into(),
        "column_name" => here("name"),
        "column_type" => here("type"),
        "default_value" => here("default"),
        "indexed" => here("index"),
        "unique_key" => here("unique"),
        "default_expr" | "default_sql" => {
            "it is `default` here, with SQL without quotes: `default = now()`".into()
        }
        _ => format!(
            "there is no setting `{name}`: `#[column]` takes `name`, `type`, `default`, `comment`, `index`, `unique` \
             and `renamed_from`. Other settings of SeaORM go into `#[sea_orm(..)]`"
        ),
    }
}

/// Returns the text that is the value of the setting `name`. Fails when it is missing, empty or something else.
fn text_of(name: &Ident, value: Option<&[TokenTree]>) -> syn::Result<LitStr> {
    let written = value.map_or_else(|| name.to_token_stream(), join);
    if value.is_some()
        && let Ok(text) = syn::parse2::<LitStr>(written.clone())
        && !text.value().trim().is_empty()
    {
        return Ok(text);
    }
    let message = match name.unraw().to_string().as_str() {
        "type" => "`type` takes a text: `type = \"text\"`".to_owned(),
        "unique" => "`unique` takes the name of a group: `unique = \"place\"`. For one column, write `#[unique]`"
            .to_owned(),
        name => format!("`{name}` takes a text: `{name} = \"..\"`"),
    };
    Err(syn::Error::new_spanned(written, message))
}

/// Writes a setting with a text as `key` of SeaORM. Fails without a text.
fn read_text(name: &Ident, key: &str, value: Option<&[TokenTree]>) -> syn::Result<TokenStream> {
    let text = text_of(name, value)?;
    let key = Ident::new(key, name.span());
    Ok(quote!(#key = #text))
}

/// Writes `type` as `column_type`. Fails when the type is unknown, or cannot store the type `ty` of the field.
fn read_type(name: &Ident, value: Option<&[TokenTree]>, ty: &Type) -> syn::Result<TokenStream> {
    let text = text_of(name, value)?;
    let value = text.value();
    let (stores, written) =
        column_type(&value).map_err(|message| syn::Error::new_spanned(&text, message))?;
    let (kind, of_field) = kind_of(ty);
    if kind != stores && kind != Kind::Other {
        let message = format!(
            "a field of type `{of_field}` cannot be stored as `{}`: remove `type`, or change the type of the field",
            value.trim()
        );
        return Err(syn::Error::new_spanned(&text, message));
    }
    let key = Ident::new("column_type", name.span());
    let written = LitStr::new(&written, text.span());
    Ok(quote!(#key = #written))
}

/// Returns what a type of SQL stores, and its variant of `ColumnType`. Fails with a message.
fn column_type(text: &str) -> Result<(Kind, String), &'static str> {
    let text = text.trim();
    let (name, numbers) = match text.split_once('(') {
        None => (text, Vec::new()),
        Some((name, rest)) => {
            let inside = rest.strip_suffix(')').ok_or(TYPES)?;
            let numbers = inside.split(',').map(|number| number_of(number.trim()));
            (
                name.trim_end(),
                numbers.collect::<Option<_>>().ok_or(TYPES)?,
            )
        }
    };
    match (name, numbers.as_slice()) {
        ("text", []) => Ok((Kind::Text, "Text".to_owned())),
        ("jsonb", []) => Ok((Kind::Json, "JsonBinary".to_owned())),
        ("char" | "varchar", [0]) => Err("a length begins at 1"),
        ("char", [length]) => Ok((Kind::Text, format!("Char(Some({length}))"))),
        ("varchar", [length]) => Ok((
            Kind::Text,
            format!("String(sea_orm::sea_query::StringLen::N({length}))"),
        )),
        ("decimal", [0, _]) => Err("a precision begins at 1"),
        ("decimal", [precision, scale]) if scale > precision => Err(
            "the scale is larger than the precision: `decimal(16, 4)` has 16 digits, 4 of them behind the point",
        ),
        ("decimal", [precision, scale]) => Ok((
            Kind::Decimal,
            format!("Decimal(Some(({precision}, {scale})))"),
        )),
        _ => Err(TYPES),
    }
}

/// Reads a number that has only digits.
fn number_of(text: &str) -> Option<u32> {
    let has_digits = text.chars().all(|letter| letter.is_ascii_digit());
    text.parse().ok().filter(|_| has_digits)
}

/// Returns what a field of type `ty` holds, also inside `Option`, and the last name in its type.
fn kind_of(ty: &Type) -> (Kind, String) {
    if let Some(inside) = inside_option(ty) {
        return syn::parse2(inside).map_or((Kind::Other, String::new()), |ty| kind_of(&ty));
    }
    let name = match ty {
        // What `$ty:ty` of a `macro_rules!` becomes.
        Type::Group(group) => return kind_of(&group.elem),
        Type::Path(path) => path.path.segments.last().map(|last| last.ident.to_string()),
        _ => None,
    };
    let name = name.unwrap_or_default();
    let kind = match name.as_str() {
        "String" => Kind::Text,
        "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" => Kind::Whole,
        "f32" | "f64" => Kind::Float,
        "Decimal" | "BigDecimal" => Kind::Decimal,
        "bool" => Kind::Flag,
        "Json" => Kind::Json,
        _ => Kind::Other,
    };
    (kind, name)
}

/// Writes `default` as `default_value` or `default_expr`. Fails when it is neither a value that fits the type `ty` of
/// the field nor SQL.
fn read_default(name: &Ident, value: Option<&[TokenTree]>, ty: &Type) -> syn::Result<TokenStream> {
    let Some(value) = value else {
        return Err(syn::Error::new_spanned(name, DEFAULTS));
    };
    let tokens = join(value);
    let Ok(literal) = syn::parse2::<Lit>(tokens.clone()) else {
        let sql = read_sql(value)?;
        let key = Ident::new("default_expr", name.span());
        let sql = Literal::string(&sql);
        let written = format!("sea_orm::sea_query::Expr::cust({sql})");
        let written = LitStr::new(&written, tokens.span());
        return Ok(quote!(#key = #written));
    };
    check_value(&literal, ty).map_err(|message| syn::Error::new_spanned(&tokens, message))?;
    let key = Ident::new("default_value", name.span());
    Ok(quote!(#key = #tokens))
}

/// Checks that a value fits the type `ty` of the field, and is not SQL in quotes. Fails with a message.
fn check_value(literal: &Lit, ty: &Type) -> Result<(), String> {
    if let Lit::Str(text) = literal {
        check_text(&text.value())?;
    }
    let is_text = matches!(literal, Lit::Str(_));
    let is_flag = matches!(literal, Lit::Bool(_));
    let is_whole = matches!(literal, Lit::Int(number) if !number.suffix().starts_with('f'));
    let is_number = matches!(literal, Lit::Int(_) | Lit::Float(_));
    if !is_text && !is_flag && !is_number {
        return Err(DEFAULTS.to_owned());
    }
    let (kind, of_field) = kind_of(ty);
    let (fits, takes) = match kind {
        Kind::Text => (is_text, "a text"),
        Kind::Whole => (is_whole, "a whole number"),
        Kind::Float | Kind::Decimal => (is_number, "a number"),
        Kind::Flag => (is_flag, "`true` or `false`"),
        Kind::Json | Kind::Other => (true, ""),
    };
    if !fits {
        return Err(format!("the default of `{of_field}` is {takes}"));
    }
    let (number, suffix) = match literal {
        Lit::Float(number) => (number.base10_digits(), number.suffix()),
        Lit::Int(number) if !is_whole => (number.base10_digits(), number.suffix()),
        _ => return Ok(()),
    };
    if kind == Kind::Decimal {
        check_digits(number, suffix, &of_field)?;
    }
    Ok(())
}

/// Checks that a number for a field of the exact type `of_field` keeps its digits in the float that SeaORM makes of it.
/// Fails with a message that has the exact form.
fn check_digits(number: &str, suffix: &str, of_field: &str) -> Result<(), String> {
    let kept = if suffix == "f32" { 6 } else { 15 };
    let digits = number.split(['e', 'E']).next().unwrap_or_default();
    let digits: String = digits.chars().filter(char::is_ascii_digit).collect();
    if digits.trim_matches('0').len() <= kept {
        return Ok(());
    }
    Err(format!(
        "this number is passed on as a float, which keeps {kept} digits, and `{of_field}` is exact: write \
         `default = sql(\"{number}\")`"
    ))
}

/// Checks that a text is not SQL in quotes, which the database would store as a text or read once. Fails with a message
/// that has the SQL.
fn check_text(text: &str) -> Result<(), String> {
    let text = text.trim();
    let call = text.strip_suffix("()");
    if call.is_none() && !is_word(text) {
        return Ok(());
    }
    let begin = "in quotes this is a text and not SQL.";
    if call.is_none_or(|name| syn::parse_str::<Ident>(name).is_ok()) {
        Err(format!("{begin} Remove the quotes: `default = {text}`"))
    } else {
        let sql = Literal::string(text);
        Err(format!("{begin} Write `default = sql({sql})`"))
    }
}

/// Tells whether this is a word of SQL that needs no quotes.
fn is_word(text: &str) -> bool {
    WORDS.iter().any(|word| word.eq_ignore_ascii_case(text))
}

/// Returns the SQL of a `default` that is no literal: `now()`, `CURRENT_TIMESTAMP` or `sql("..")`. Fails for the rest.
fn read_sql(value: &[TokenTree]) -> syn::Result<String> {
    match value {
        [TokenTree::Ident(word)] if is_word(&word.to_string()) => return Ok(word.to_string()),
        [TokenTree::Ident(sql)] if sql == "sql" => return Err(mistake(value, SQL)),
        [TokenTree::Ident(name), TokenTree::Group(group)]
            if group.delimiter() == Delimiter::Parenthesis =>
        {
            let arguments = group.stream();
            if name == "sql" {
                return match split(arguments.clone()).as_slice() {
                    [] => Err(syn::Error::new_spanned(name, SQL)),
                    [part] => syn::parse2::<LitStr>(join(part))
                        .ok()
                        .map(|text| text.value())
                        .filter(|text| !text.trim().is_empty())
                        .ok_or_else(|| mistake(part, SQL)),
                    _ => Err(syn::Error::new_spanned(arguments, SQL)),
                };
            }
            let name = name.unraw();
            return if arguments.is_empty() {
                // Not the text of the tokens, which is `now ()`.
                Ok(format!("{name}()"))
            } else {
                let message =
                    format!("write SQL with arguments as a text: `default = sql(\"{name}(..)\")`");
                Err(mistake(value, message))
            };
        }
        _ => {}
    }
    let path = match syn::parse2(join(value)) {
        Ok(Expr::Path(path)) => text_of_path(&path),
        Ok(Expr::Call(call)) if matches!(*call.func, Expr::Path(_)) => {
            let arguments = if call.args.is_empty() { "" } else { ".." };
            format!("{}({arguments})", text_of_path(&call.func))
        }
        _ => return Err(mistake(value, DEFAULTS)),
    };
    let message = format!(
        "the database cannot read `{path}` of your program. Write the value itself, `default = 0` or \
         `default = \"draft\"`, or SQL as `default = sql(\"..\")`"
    );
    Err(mistake(value, message))
}

/// Returns the text of a path without the spaces that printed tokens have.
fn text_of_path(path: &impl ToTokens) -> String {
    let text = path.to_token_stream().to_string();
    text.replace(" :: ", "::")
        .replace("< ", "<")
        .replace(" >", ">")
}
