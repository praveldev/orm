//! Reads the attributes of a struct with `#[entity]`, and reports what is wrong with them.

use proc_macro2::{Ident, TokenStream, TokenTree};
use quote::ToTokens;
use syn::{
    Attribute, Expr, ExprLit, Field, Fields, ItemStruct, Lit, LitStr, Meta, MetaNameValue, Path,
    PathArguments, Token, Type, ext::IdentExt, parse::Parser, parse_quote_spanned,
    punctuated::Punctuated, spanned::Spanned,
};

use crate::{column, constants::Constant, errors::Errors, json::Json, names};

/// Where the attribute belongs.
pub const PLACE: &str = "`#[entity]` goes on a struct with named fields: `struct User { .. }`";

/// The names that the generated module has of its own, which hide those of the file.
const TAKEN: [&str; 12] = [
    "Model",
    "Entity",
    "Column",
    "Relation",
    "ActiveModel",
    "PrimaryKey",
    "Result",
    "EntityTrait",
    "EnumIter",
    "PrimaryKeyTrait",
    "DerivePrimaryKey",
    "sea_orm",
];

/// The types of numbers and `bool`, which are not times.
const NOT_TIMES: [&str; 11] = [
    "bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64",
];

/// What `#[entity]` and the attributes of the fields say.
pub struct Entity {
    /// The name of the table.
    pub table: LitStr,
    /// Whether the user writes `impl ActiveModelBehavior`.
    pub hooks: bool,
    /// How the row is written as JSON.
    pub json: Json,
    /// Whether a field is a primary key.
    has_key: bool,
    /// The field with `#[delete_date]`.
    pub delete_date: Option<DeleteDate>,
    /// The fields with `#[belongs_to]`.
    pub relations: Vec<Relation>,
    /// The constants for the columns.
    pub constants: Vec<Constant>,
}

/// A `#[delete_date]`.
pub struct DeleteDate {
    /// The variant of `Column`.
    pub column: Ident,
    /// The `#[cfg(..)]` of the field.
    pub conditions: Vec<Attribute>,
}

/// A `#[belongs_to]`.
pub struct Relation {
    /// The field that refers to the other table.
    pub field: Ident,
    /// Its variant of `Column`.
    pub from: Ident,
    /// Its variant of `Relation`.
    pub variant: Ident,
    /// The `#[cfg(..)]` of the field.
    pub conditions: Vec<Attribute>,
    /// Whether `Related` is written for it: `false` with `related = false`.
    pub related: bool,
    /// The row or the entity of the other table, as written.
    pub target: Path,
    /// The variant of `Column` of the other table.
    pub to: Ident,
    /// `on_delete` and `on_update`, each with its action.
    pub actions: Vec<(Ident, Ident)>,
}

/// Reads the declaration, and leaves in `row` only attributes that SeaORM and other derives know.
pub fn read(arguments: TokenStream, row: &mut ItemStruct, errors: &mut Errors) -> Entity {
    let mut entity = read_arguments(arguments, row, errors);
    let generics = &row.generics;
    let message = "a table has no generic parameters: remove them";
    if generics.lt_token.is_some() {
        errors.push(generics, message);
    } else if let Some(clause) = &generics.where_clause {
        errors.push(clause, message);
    }
    for attribute in &row.attrs {
        if attribute.path().is_ident("sea_orm") && mentions(attribute, "table_name") {
            let message = "the name of the table is the argument of `#[entity]`";
            errors.push(attribute, message);
        }
    }
    let Fields::Named(fields) = &mut row.fields else {
        errors.push(&row.ident, PLACE);
        return entity;
    };
    for field in &mut fields.named {
        read_field(field, &row.ident, &mut entity, errors);
    }
    if !entity.has_key {
        let name = &row.ident;
        let message = format!("`{name}` has no primary key: mark a field with `#[primary_key]`");
        errors.push(name, message);
    }
    entity
}

/// Reads the arguments of `#[entity]` on the struct `row`, and what the row says about its JSON.
fn read_arguments(arguments: TokenStream, row: &mut ItemStruct, errors: &mut Errors) -> Entity {
    let message = "`#[entity]` takes the name of the table, and then `camel_case` and `hooks`: \
                   `#[entity(\"users\", camel_case)]`";
    let mut table = None;
    let mut hooks = false;
    let mut camel_case = None;
    for (index, argument) in split(arguments, message, errors).into_iter().enumerate() {
        match argument {
            Expr::Lit(ExprLit {
                lit: Lit::Str(text),
                ..
            }) if index == 0 => {
                if text.value().trim().is_empty() {
                    errors.push(&text, "the name of the table is empty");
                } else if text.value().contains('.') {
                    let message = "a name with a dot is not a schema and a table: write the schema as \
                                   `#[sea_orm(schema_name = \"..\")]`";
                    errors.push(&text, message);
                }
                table = Some(text);
            }
            Expr::Path(word) if word.path.is_ident("hooks") && !hooks => hooks = true,
            Expr::Path(word) if word.path.is_ident("camel_case") && camel_case.is_none() => {
                camel_case = word.path.get_ident().cloned();
            }
            other => errors.push(other, message),
        }
    }
    let json = Json::read(row, camel_case, errors);
    let name = &row.ident;
    let default = || LitStr::new(&names::snake(&name.unraw().to_string()), name.span());
    Entity {
        table: table.unwrap_or_else(default),
        hooks,
        json,
        has_key: false,
        delete_date: None,
        relations: Vec::new(),
        constants: Vec::new(),
    }
}

/// Reads the attributes of a field of the struct `row`, and replaces those of this crate with what SeaORM reads.
fn read_field(field: &mut Field, row: &Ident, entity: &mut Entity, errors: &mut Errors) {
    let Some(name) = field.ident.clone() else {
        return;
    };
    // SeaORM would panic.
    let Some(variant) = names::column(&name) else {
        report_name(&name, errors);
        let is_key = |attribute: &Attribute| attribute.path().is_ident("primary_key");
        entity.has_key |= field.attrs.iter().any(is_key);
        return;
    };
    let conditions: Vec<_> = field
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("cfg"))
        .cloned()
        .collect();
    entity
        .constants
        .extend(Constant::read(&name, &variant, &field.attrs));
    // Read before the attributes of this crate become some of SeaORM.
    let of_sea_orm = column::settings_of_sea_orm(&field.attrs);
    let is_unique = of_sea_orm.iter().any(|setting| setting == "unique")
        || field.attrs.iter().any(|one| one.path().is_ident("unique"));
    let mut settings = Vec::new();
    let mut seen = Vec::new();
    for attribute in &mut field.attrs {
        let is_sea_orm = attribute.path().is_ident("sea_orm");
        let kind = match attribute.path().get_ident().map(Ident::to_string) {
            Some(_) if is_sea_orm && mentions(attribute, "primary_key") => "primary_key".to_owned(),
            Some(kind) => kind,
            None => continue,
        };
        match kind.as_str() {
            "primary_key" | "unique" | "delete_date" | "belongs_to" | "column" => {}
            "cfg_attr" => {
                entity.has_key |= read_conditional(attribute, errors);
                continue;
            }
            _ => continue,
        }
        if seen.contains(&kind) {
            errors.push(attribute, format!("`#[{kind}]` is written twice"));
            continue;
        }
        let span = attribute.span();
        let arguments = arguments_of(&attribute.meta);
        match kind.as_str() {
            "primary_key" => {
                entity.has_key = true;
                if arguments.is_empty() {
                    *attribute = parse_quote_spanned!(span=> #[sea_orm(primary_key)]);
                } else if is_not_generated(&arguments) {
                    *attribute = parse_quote_spanned!(span=> #[sea_orm(primary_key, #arguments)]);
                } else if !is_sea_orm {
                    let message = "`#[primary_key]` takes nothing or `auto_increment = false`";
                    errors.push(arguments, message);
                }
            }
            "belongs_to" => {
                if let Some(mut relation) = read_relation(&name, &variant, attribute, errors) {
                    relation.conditions = conditions.clone();
                    check_relation(&relation, row, &field.ty, entity, errors);
                    entity.relations.push(relation);
                }
            }
            "column" => {
                settings = column::read(&attribute.meta, &field.ty, errors);
                if let Some(written) = column::write(&settings) {
                    *attribute = parse_quote_spanned!(span=> #[sea_orm(#written)]);
                }
            }
            _ => {
                if !arguments.is_empty() {
                    errors.push(arguments, format!("`#[{kind}]` takes no arguments"));
                }
                if kind == "unique" {
                    *attribute = parse_quote_spanned!(span=> #[sea_orm(unique)]);
                } else if entity.delete_date.is_some() {
                    errors.push(attribute, "a table has one `#[delete_date]`");
                } else {
                    entity.delete_date = Some(DeleteDate {
                        column: variant.clone(),
                        conditions: conditions.clone(),
                    });
                    check_delete_date(&field.ty, errors);
                }
            }
        }
        seen.push(kind);
    }
    column::compare(&settings, &of_sea_orm, is_unique, errors);
    // A `#[column]` that is still there has no settings.
    field.attrs.retain(|attribute| {
        let path = attribute.path();
        !["delete_date", "belongs_to", "column"]
            .iter()
            .any(|name| path.is_ident(name))
    });
}

/// Reports a field whose variant of `Column` would not be a name in Rust.
fn report_name(name: &Ident, errors: &mut Errors) {
    let message = format!(
        "`{name}` gives no name for a variant of `Column`: begin it with a letter, and keep the name in the database \
         with `#[column(name = \"..\")]`"
    );
    errors.push(name, message);
}

/// Reports the type of a `#[delete_date]` that cannot hold the time of the deletion, or its absence.
fn check_delete_date(ty: &Type, errors: &mut Errors) {
    match inside_option(ty) {
        None => {
            let message = "a row that is not deleted has no such time: write `Option<..>`";
            errors.push(ty, message);
        }
        Some(inside) if NOT_TIMES.contains(&inside.to_string().as_str()) => {
            let message = "the column holds the time of the deletion: write a type of time, such as \
                           `Option<ChronoDateTimeUtc>`";
            errors.push(ty, message);
        }
        Some(_) => {}
    }
}

/// Reads a `#[cfg_attr]` of a field, and reports the attributes of this crate in it: whether they apply is decided
/// after the macro ran. Tells whether it makes the field a primary key.
fn read_conditional(attribute: &Attribute, errors: &mut Errors) -> bool {
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let metas = attribute.parse_args_with(parser).unwrap_or_default();
    let mut has_key = false;
    // The first one is the condition.
    for meta in metas.iter().skip(1) {
        let path = meta.path();
        has_key |= path.is_ident("primary_key")
            || path.is_ident("sea_orm") && contains(arguments_of(meta), "primary_key");
        for name in [
            "primary_key",
            "unique",
            "delete_date",
            "belongs_to",
            "column",
        ] {
            if path.is_ident(name) {
                let message = format!(
                    "`#[{name}]` cannot be inside `#[cfg_attr]`: write the field twice, each under its own `#[cfg]`, \
                     or the entity by hand"
                );
                errors.push(meta, message);
            }
        }
    }
    has_key
}

/// Reads a `#[belongs_to]` on the field `name`, whose variant of `Column` is `from`. Returns `None` without a target,
/// which is reported.
fn read_relation(
    name: &Ident,
    from: &Ident,
    attribute: &Attribute,
    errors: &mut Errors,
) -> Option<Relation> {
    let message = "`#[belongs_to]` takes an entity, and then `to`, `on_delete`, `on_update` and `related = false`: \
                   `#[belongs_to(User, on_delete = Cascade)]`";
    let arguments = arguments_of(&attribute.meta);
    if arguments.is_empty() || matches!(attribute.meta, Meta::NameValue(_)) {
        errors.push(attribute, message);
        return None;
    }
    let mut arguments = split(arguments, message, errors).into_iter();
    let target = match arguments.next()? {
        Expr::Path(target) if target.qself.is_none() => target.path,
        other => {
            errors.push(other, message);
            return None;
        }
    };
    let mut to = None;
    let mut related = true;
    let mut actions: Vec<(Ident, Ident)> = Vec::new();
    for argument in arguments {
        if related && let Some(value) = read_related(&argument) {
            related = false;
            if !is_false(value) {
                let message = "`related` takes only `false`: `Related` is written without it";
                errors.push(value, message);
            }
            continue;
        }
        match read_setting(&argument) {
            Some((key, value)) if key == "to" && to.is_none() => {
                to = names::column(&value);
                if to.is_none() {
                    report_name(&value, errors);
                }
            }
            Some((key, value))
                if (key == "on_delete" || key == "on_update")
                    && actions.iter().all(|(other, _)| *other != key) =>
            {
                actions.push((key, value));
            }
            _ => errors.push(argument, message),
        }
    }
    Some(Relation {
        field: name.clone(),
        from: from.clone(),
        variant: names::relation(name)?,
        conditions: Vec::new(),
        related,
        to: to.unwrap_or_else(|| Ident::new("Id", target.span())),
        target,
        actions,
    })
}

/// Reports what would compile and mean something else, or fail far from the field: a relation of the struct `row` on a
/// field of type `ty`.
fn check_relation(
    relation: &Relation,
    row: &Ident,
    ty: &Type,
    entity: &Entity,
    errors: &mut Errors,
) {
    let target = &relation.target;
    let is_own = target.is_ident(row) && (row == "Model" || row == "Entity");
    if !is_own && TAKEN.iter().any(|name| target.is_ident(name)) {
        let name = target.to_token_stream();
        let message = format!(
            "`{name}` is a name of the generated module here: write `self::{name}` for the one of this file"
        );
        errors.push(target, message);
    }
    for (_, action) in &relation.actions {
        if action == "SetNull" && inside_option(ty).is_none() {
            let message = "a column that is not nullable cannot be set to `NULL`: write `Option<..>` as the type of \
                           the field";
            errors.push(action, message);
        }
    }
    let field = &relation.field;
    let same = |other: &&Relation| other.variant == relation.variant && other.field != *field;
    if let Some(other) = entity.relations.iter().find(same) {
        let message = format!(
            "`{}` and `{field}` would both be `Relation::{}`: rename one of them",
            other.field, relation.variant
        );
        errors.push(field, message);
    }
}

/// Returns the value of `related = value`.
fn read_related(argument: &Expr) -> Option<&Expr> {
    match argument {
        Expr::Assign(setting) => match &*setting.left {
            Expr::Path(key) if key.path.is_ident("related") => Some(&setting.right),
            _ => None,
        },
        _ => None,
    }
}

/// Tells whether an expression is `false`.
fn is_false(value: &Expr) -> bool {
    matches!(value, Expr::Lit(ExprLit { lit: Lit::Bool(flag), .. }) if !flag.value)
}

/// Returns the two names of `key = value`.
fn read_setting(argument: &Expr) -> Option<(Ident, Ident)> {
    let Expr::Assign(setting) = argument else {
        return None;
    };
    match (&*setting.left, &*setting.right) {
        (Expr::Path(key), Expr::Path(value)) => Some((
            key.path.get_ident()?.clone(),
            value.path.get_ident()?.clone(),
        )),
        _ => None,
    }
}

/// Splits arguments at their commas. What cannot be read is reported with `message`.
fn split(arguments: TokenStream, message: &str, errors: &mut Errors) -> Vec<Expr> {
    match Punctuated::<Expr, Token![,]>::parse_terminated.parse2(arguments) {
        Ok(arguments) => arguments.into_iter().collect(),
        Err(error) => {
            errors.add(syn::Error::new(error.span(), message));
            Vec::new()
        }
    }
}

/// Returns what is written behind the name of an attribute, without its brackets.
pub fn arguments_of(meta: &Meta) -> TokenStream {
    match meta {
        Meta::Path(_) => TokenStream::new(),
        Meta::List(list) => list.tokens.clone(),
        Meta::NameValue(setting) => setting.value.to_token_stream(),
    }
}

/// Tells whether `name` is among the arguments of an attribute, which is not parsed.
pub fn mentions(attribute: &Attribute, name: &str) -> bool {
    contains(arguments_of(&attribute.meta), name)
}

/// Tells whether `name` is one of these tokens, outside brackets.
pub fn contains(tokens: TokenStream, name: &str) -> bool {
    tokens
        .into_iter()
        .any(|token| matches!(token, TokenTree::Ident(word) if word == name))
}

/// Tells whether these are the arguments `auto_increment = false`.
fn is_not_generated(arguments: &TokenStream) -> bool {
    syn::parse2::<MetaNameValue>(arguments.clone())
        .is_ok_and(|setting| setting.path.is_ident("auto_increment") && is_false(&setting.value))
}

/// Returns what is inside `Option<..>`, or `None` for another type. SeaORM looks for this text too, so a longer path
/// does not count.
pub fn inside_option(ty: &Type) -> Option<TokenStream> {
    match ty {
        // What `$ty:ty` of a `macro_rules!` becomes.
        Type::Group(group) => inside_option(&group.elem),
        Type::Path(path) if path.path.segments.len() == 1 => {
            let part = path.path.segments.first()?;
            match &part.arguments {
                PathArguments::AngleBracketed(inside) if part.ident == "Option" => {
                    Some(inside.args.to_token_stream())
                }
                _ => None,
            }
        }
        _ => None,
    }
}
