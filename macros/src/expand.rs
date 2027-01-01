//! Writes the module, the alias and the constant that `#[entity]` stands for.

use proc_macro2::{Ident, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::{
    Attribute, Item, ItemStruct, Meta, Path, Token, Type, ext::IdentExt, parse_quote,
    punctuated::Punctuated, spanned::Spanned,
};

use crate::{
    errors::Errors,
    json::OF_INTERFACE,
    names,
    parse::{self, DeleteDate, Entity, Relation},
};

/// The derives that every row has.
const ALWAYS: [&str; 4] = ["Clone", "Debug", "PartialEq", "DeriveEntityModel"];

/// Expands `#[entity]`. `with_openapi` tells whether the row gets a schema. With an error, the struct is written
/// without what needs the macro, so that its name exists.
pub fn expand(arguments: TokenStream, item: TokenStream, with_openapi: bool) -> TokenStream {
    let mut errors = Errors::default();
    let mut row = match syn::parse2::<Item>(item.clone()) {
        Ok(Item::Struct(row)) => row,
        other => {
            match other {
                Ok(other) => errors.push(names::name_of(&other), parse::PLACE),
                Err(error) => errors.add(error),
            }
            return quote!(#errors #item);
        }
    };
    let mut plain = row.clone();
    let entity = parse::read(arguments, &mut row, &mut errors);
    if errors.is_empty() {
        return write(row, &entity, with_openapi);
    }
    // The derives stay, so that their attributes on fields are known and only one with a typing error is not.
    let attributes = std::mem::take(&mut plain.attrs);
    plain.attrs = without_known_derives(attributes.into_iter().filter(is_plain));
    for field in &mut plain.fields {
        field.attrs.retain(is_plain);
    }
    quote!(#errors #[derive(Clone, Debug, PartialEq)] #plain)
}

/// Tells whether an attribute has a meaning without the macro, or is one that nobody knows.
fn is_plain(attribute: &Attribute) -> bool {
    const OURS: [&str; 6] = [
        "primary_key",
        "unique",
        "delete_date",
        "belongs_to",
        "column",
        "sea_orm",
    ];
    // A `#[cfg_attr]` can have one of them inside.
    let is_conditional = attribute.path().is_ident("cfg_attr");
    !OURS.iter().chain(&OF_INTERFACE).any(|name| {
        attribute.path().is_ident(name) || is_conditional && parse::mentions(attribute, name)
    })
}

/// Takes the derives that every row has out of the lists of the user, and leaves the other attributes as they are.
fn without_known_derives(attributes: impl Iterator<Item = Attribute>) -> Vec<Attribute> {
    attributes
        .filter_map(|attribute| {
            let parser = Punctuated::<Path, Token![,]>::parse_terminated;
            let derives = match attribute.parse_args_with(parser) {
                Ok(derives) if attribute.path().is_ident("derive") => derives,
                _ => return Some(attribute),
            };
            let derives: Vec<_> = derives
                .into_iter()
                .filter(|path| !ALWAYS.iter().any(|known| ends_with(path, known)))
                .collect();
            (!derives.is_empty()).then(|| parse_quote!(#[derive(#(#derives),*)]))
        })
        .collect()
}

/// Writes everything for a struct without mistakes.
fn write(mut row: ItemStruct, entity: &Entity, with_openapi: bool) -> TokenStream {
    let name = row.ident.clone();
    let module = names::module(&name);
    let outside = row.vis.clone();
    let inside = names::deeper_visibility(&outside);
    // What is conditional is so as a whole.
    let (conditions, attributes): (Vec<_>, _) = row
        .attrs
        .into_iter()
        .partition(|attribute| attribute.path().is_ident("cfg"));
    row.attrs = row_attributes(attributes, &name, entity, with_openapi);
    row.ident = Ident::new("Model", name.span());
    row.vis = inside.clone();
    for field in &mut row.fields {
        field.vis = names::deeper_visibility(&field.vis);
        field.ty = Type::Verbatim(names::deeper(field.ty.to_token_stream()));
    }
    let checks = entity.json.checks(&row);
    let relations = write_relations(entity, &name, &inside);
    let soft_delete = entity
        .delete_date
        .as_ref()
        .map(|DeleteDate { column, conditions }| {
            quote! {
                #(#conditions)*
                impl ::pravel_orm::SoftDelete for Entity {
                    const DELETED_AT: Column = Column::#column;
                }
            }
        });
    let constants = entity.constants.iter().map(|one| one.write(&inside));
    let hooks =
        (!entity.hooks).then(|| quote!(impl sea_orm::ActiveModelBehavior for ActiveModel {}));
    let queries = write_queries(entity, &inside);
    // An error about these names, such as a second module `user`, is shown at the name of the struct.
    let span = name.span();
    let alias = quote_spanned!(span=> use #module::Model as #name;);
    let constant = quote_spanned!(span=> const #name: #module::Entity = #module::Entity;);
    let table = entity.table.value();
    let about_module = format!(" The table `{table}`: its entity, columns and active model.");
    let about_entity =
        format!(" The entity of the table `{table}`, where SeaORM takes it as a value.");
    let content = quote! {
        #[allow(unused_imports)]
        use super::*;
        #[allow(unused_imports)]
        use ::pravel_orm::sea_orm::{self, DerivePrimaryKey, EntityTrait, EnumIter, PrimaryKeyTrait};
        #[allow(unused_imports)]
        use ::std::result::Result;

        #checks
        #row
        #(#constants)*
        #relations
        #soft_delete
        #hooks

        impl ::pravel_orm::EntityTarget for Model {
            type Entity = Entity;
        }

        #queries
    };
    let declared = quote_spanned!(span=> mod #module { #content });
    quote! {
        #(#conditions)*
        #[doc = #about_module]
        #[allow(clippy::module_inception)]
        #outside #declared
        #(#conditions)*
        #[allow(unused_imports)]
        #outside #alias
        #(#conditions)*
        #[doc = #about_entity]
        #[allow(non_upper_case_globals, dead_code)]
        #outside #constant
    }
}

/// Returns the attributes of the row: the comment, how it is written as JSON, the derives and the table, and then what
/// else the user wrote.
fn row_attributes(
    attributes: Vec<Attribute>,
    name: &Ident,
    entity: &Entity,
    with_openapi: bool,
) -> Vec<Attribute> {
    let table = &entity.table;
    let mut settings = quote!(table_name = #table);
    let (mut output, others): (Vec<_>, Vec<_>) = attributes
        .into_iter()
        .partition(|attribute| attribute.path().is_ident("doc"));
    let (of_table, others): (Vec<_>, Vec<_>) = others
        .into_iter()
        .partition(|attribute| attribute.path().is_ident("sea_orm"));
    settings.extend(of_table.iter().filter_map(more_settings));
    let schema_names = write_schema_names(
        &others,
        name,
        entity.json.writes_schema(&others, with_openapi),
    );
    output.extend(entity.json.attribute(&others, with_openapi));
    output.push(parse_quote!(#[derive(Clone, Debug, PartialEq, sea_orm::DeriveEntityModel)]));
    output.push(parse_quote!(#[sea_orm(#settings)]));
    output.extend(without_known_derives(others.into_iter()));
    output.extend(schema_names);
    output
}

/// Gives the schema of an OpenAPI document the name of the struct, under the condition of the `derive(JsonSchema)` or
/// the
/// `#[dto]` that writes it, and always when this macro does (`is_ours`). Otherwise every table is
/// called `Model` there. Nothing is written when the user gives a name.
fn write_schema_names(attributes: &[Attribute], name: &Ident, is_ours: bool) -> Vec<Attribute> {
    let name = name.unraw().to_string();
    // `#[dto]` knows `#[schemars]` only with a feature that is not visible here. It always derives serde, whose name
    // schemars takes too, and which JSON does not contain.
    let of_dto = quote!(serde(rename = #name));
    let of_derive = quote!(schemars(rename = #name));
    let (mut dto, mut derive) = (false, is_ours);
    let mut conditional = Vec::new();
    for attribute in attributes {
        let mut metas = vec![attribute.meta.clone()];
        let mut condition = None;
        if attribute.path().is_ident("cfg_attr") {
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            // One that cannot be read is left to rustc.
            let Ok(inside) = attribute.parse_args_with(parser) else {
                continue;
            };
            let mut inside = inside.into_iter();
            condition = inside.next();
            metas = inside.collect();
        }
        if metas.iter().any(gives_name) {
            return Vec::new();
        }
        let has_dto = metas.iter().any(|meta| ends_with(meta.path(), "dto"));
        let has_derive = metas.iter().any(derives_schema);
        match condition {
            None => {
                dto |= has_dto;
                derive |= has_derive;
            }
            Some(condition) if has_dto => {
                conditional.push(parse_quote!(#[cfg_attr(#condition, #of_dto)]));
            }
            Some(condition) if has_derive => {
                conditional.push(parse_quote!(#[cfg_attr(#condition, #of_derive)]));
            }
            Some(_) => {}
        }
    }
    // A name without a condition is enough for the others.
    if dto {
        vec![parse_quote!(#[#of_dto])]
    } else if derive {
        vec![parse_quote!(#[#of_derive])]
    } else {
        conditional
    }
}

/// Tells whether the user names the type for serde or schemars here.
fn gives_name(meta: &Meta) -> bool {
    let path = meta.path();
    (path.is_ident("schemars") || path.is_ident("serde"))
        && parse::contains(parse::arguments_of(meta), "rename")
}

/// Tells whether this is a `derive` with `JsonSchema`.
fn derives_schema(meta: &Meta) -> bool {
    meta.path().is_ident("derive") && parse::contains(parse::arguments_of(meta), "JsonSchema")
}

/// Returns the settings of a `#[sea_orm(..)]` with a comma in front, and without one at the end.
fn more_settings(attribute: &Attribute) -> Option<TokenStream> {
    let list = attribute.meta.require_list().ok()?;
    let mut tokens: Vec<_> = list.tokens.clone().into_iter().collect();
    tokens.pop_if(|last| matches!(last, TokenTree::Punct(punct) if punct.as_char() == ','));
    (!tokens.is_empty()).then(|| quote!(, #(#tokens)*))
}

/// Tells whether the last segment of `path` is `name`.
fn ends_with(path: &Path, name: &str) -> bool {
    path.segments.last().is_some_and(|last| last.ident == name)
}

/// Writes the enum `Relation` of the row `name`, how its tables are joined, and `Related` in both directions.
fn write_relations(entity: &Entity, name: &Ident, visibility: &syn::Visibility) -> TokenStream {
    let relations = &entity.relations;
    let targets: Vec<_> = relations
        .iter()
        .map(|relation| names::deeper(relation.target.to_token_stream()))
        .collect();
    let texts: Vec<_> = targets.iter().map(TokenStream::to_string).collect();
    let own = [quote!(#name).to_string(), quote!(super::#name).to_string()];
    let mut variants = TokenStream::new();
    let mut arms = TokenStream::new();
    let mut related = TokenStream::new();
    for ((relation, target), text) in relations.iter().zip(&targets).zip(&texts) {
        let Relation {
            variant,
            conditions,
            ..
        } = relation;
        let about = format!(" The relation of the column `{}`.", relation.field.unraw());
        // An error about the target is shown at the target.
        let span = relation.target.span();
        // Of another crate, the compiler accepts `Related` only for the entity itself.
        let target = if ends_with(&relation.target, "Entity") {
            target.clone()
        } else {
            quote_spanned!(span=> <#target as ::pravel_orm::EntityTarget>::Entity)
        };
        variants.extend(quote!(#(#conditions)* #[doc = #about] #variant,));
        arms.extend(write_join(relation, &target));
        // With two of them, "the users of a note" would be ambiguous.
        let rivals = relations
            .iter()
            .zip(&texts)
            .filter(|(other, _)| other.related);
        let is_only = rivals.filter(|(_, other)| *other == text).count() == 1;
        if relation.related && is_only && !own.contains(text) {
            related.extend(quote_spanned! {span=>
                #(#conditions)*
                impl sea_orm::Related<#target> for Entity {
                    /// Joins the other table.
                    fn to() -> sea_orm::RelationDef {
                        sea_orm::RelationTrait::def(&Relation::#variant)
                    }
                }

                #(#conditions)*
                impl sea_orm::Related<Entity> for #target {
                    /// Joins the other table.
                    fn to() -> sea_orm::RelationDef {
                        sea_orm::RelationTrait::def(&Relation::#variant).rev()
                    }
                }
            });
        }
    }
    quote! {
        /// The relations of the table.
        #[derive(Copy, Clone, Debug, EnumIter)]
        #visibility enum Relation { #variants }

        impl sea_orm::RelationTrait for Relation {
            /// Returns how the tables are joined.
            fn def(&self) -> sea_orm::RelationDef {
                match *self { #arms }
            }
        }

        #related
    }
}

/// Writes how a relation joins the entity `target`.
fn write_join(relation: &Relation, target: &TokenStream) -> TokenStream {
    let Relation {
        from,
        variant,
        conditions,
        to,
        actions,
        ..
    } = relation;
    let actions = actions
        .iter()
        .map(|(key, action)| quote!(.#key(sea_orm::sea_query::ForeignKeyAction::#action)));
    quote_spanned! {relation.target.span()=>
        #(#conditions)*
        Self::#variant => <Entity as EntityTrait>::belongs_to(<#target as ::std::default::Default>::default())
            .from(Column::#from)
            .to(<#target as EntityTrait>::Column::#to)
            #(#actions)*
            .into(),
    }
}

/// Writes the functions of the row that start a query.
fn write_queries(entity: &Entity, visibility: &syn::Visibility) -> TokenStream {
    let not_deleted = entity
        .delete_date
        .as_ref()
        .map(|DeleteDate { conditions, .. }| {
            quote! {
                #(#conditions)*
                /// Starts a query for the rows that are not deleted.
                #visibility fn find_not_deleted() -> sea_orm::Select<Entity> {
                    <Entity as ::pravel_orm::SoftDelete>::find_not_deleted()
                }
            }
        });
    // Unlike `find` of TypeORM, these do not look at the delete date.
    let (matching, all, one) = match &entity.delete_date {
        Some(_) => (
            " Starts a query for the rows that match, deleted ones too: `find_not_deleted` leaves them out.",
            " Starts a query for every row of the table, deleted ones too: `find_not_deleted` leaves them out.",
            " Starts a query for the row with this primary key, also when it is deleted.",
        ),
        None => (
            " Starts a query for the rows that match.",
            " Starts a query for every row of the table.",
            " Starts a query for the row with this primary key.",
        ),
    };
    quote! {
        #[allow(dead_code)]
        impl Model {
            #[doc = #matching]
            #visibility fn find(
                condition: impl sea_orm::sea_query::IntoCondition,
            ) -> sea_orm::Select<Entity> {
                sea_orm::QueryFilter::filter(<Entity as EntityTrait>::find(), condition)
            }

            #[doc = #all]
            #visibility fn find_all() -> sea_orm::Select<Entity> {
                <Entity as EntityTrait>::find()
            }

            #[doc = #one]
            #visibility fn find_by_id(
                id: impl Into<<PrimaryKey as PrimaryKeyTrait>::ValueType>,
            ) -> sea_orm::Select<Entity> {
                <Entity as EntityTrait>::find_by_id(id)
            }

            #not_deleted
        }
    }
}
