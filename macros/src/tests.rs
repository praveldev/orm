//! Unit tests of `#[entity]` on token streams.

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::parse_quote;

use crate::{expand::expand, names};

/// Returns the text of tokens without spaces, since `<<` and `< <` are the same to the compiler.
fn text(tokens: TokenStream) -> String {
    tokens.to_string().split_whitespace().collect()
}

/// Expands `#[entity("users")]` on `item` and returns the text.
fn entity(item: TokenStream) -> String {
    text(expand(quote!("users"), item, false))
}

/// EN1: the expansion of section 4 of the spec, for a table without relations.
#[test]
fn a_table_becomes_a_module() {
    let output = entity(quote! {
        /// One user.
        pub struct User {
            #[primary_key]
            pub id: i64,
            #[unique]
            pub name: String,
        }
    });
    let expected = quote! {
        #[doc = " The table `users`: its entity, columns and active model."]
        #[allow(clippy::module_inception)]
        pub mod user {
            #[allow(unused_imports)]
            use super::*;
            #[allow(unused_imports)]
            use ::pravel_orm::sea_orm::{self, DerivePrimaryKey, EntityTrait, EnumIter, PrimaryKeyTrait};
            #[allow(unused_imports)]
            use ::std::result::Result;

            const _: fn() = ::pravel_orm::__private::written_as_json::<i64>;
            const _: fn() = ::pravel_orm::__private::written_as_json::<String>;
            /// One user.
            #[::pravel::interface(response)]
            #[derive(Clone, Debug, PartialEq, sea_orm::DeriveEntityModel)]
            #[sea_orm(table_name = "users")]
            pub struct Model {
                #[sea_orm(primary_key)]
                pub id: i64,
                #[sea_orm(unique)]
                pub name: String,
            }

            #[doc = " The column `id`."]
            #[allow(non_upper_case_globals, dead_code)]
            pub const Id: Column = Column::Id;
            #[doc = " The column `name`."]
            #[allow(non_upper_case_globals, dead_code)]
            pub const Name: Column = Column::Name;

            /// The relations of the table.
            #[derive(Copy, Clone, Debug, EnumIter)]
            pub enum Relation {}

            impl sea_orm::RelationTrait for Relation {
                /// Returns how the tables are joined.
                fn def(&self) -> sea_orm::RelationDef {
                    match *self {}
                }
            }

            impl sea_orm::ActiveModelBehavior for ActiveModel {}

            impl ::pravel_orm::EntityTarget for Model {
                type Entity = Entity;
            }

            #[allow(dead_code)]
            impl Model {
                #[doc = " Starts a query for the rows that match."]
                pub fn find(
                    condition: impl sea_orm::sea_query::IntoCondition,
                ) -> sea_orm::Select<Entity> {
                    sea_orm::QueryFilter::filter(<Entity as EntityTrait>::find(), condition)
                }

                #[doc = " Starts a query for every row of the table."]
                pub fn find_all() -> sea_orm::Select<Entity> {
                    <Entity as EntityTrait>::find()
                }

                #[doc = " Starts a query for the row with this primary key."]
                pub fn find_by_id(
                    id: impl Into<<PrimaryKey as PrimaryKeyTrait>::ValueType>,
                ) -> sea_orm::Select<Entity> {
                    <Entity as EntityTrait>::find_by_id(id)
                }
            }
        }
        #[allow(unused_imports)]
        pub use user::Model as User;
        #[doc = " The entity of the table `users`, where SeaORM takes it as a value."]
        #[allow(non_upper_case_globals, dead_code)]
        pub const User: user::Entity = user::Entity;
    };
    assert_eq!(output, text(expected));
}

/// EN11 to EN13: what a relation and a delete date add, as in section 4 of the spec.
#[test]
fn a_relation_is_written_in_both_directions() {
    let output = entity(quote! {
        pub struct Note {
            #[primary_key]
            pub id: i64,
            #[belongs_to(User, on_delete = Cascade)]
            pub user_id: i64,
            #[delete_date]
            pub deleted_at: Option<ChronoDateTimeUtc>,
        }
    });
    let expected = quote! {
        pub enum Relation {
            #[doc = " The relation of the column `user_id`."]
            User,
        }

        impl sea_orm::RelationTrait for Relation {
            /// Returns how the tables are joined.
            fn def(&self) -> sea_orm::RelationDef {
                match *self {
                    Self::User => <Entity as EntityTrait>::belongs_to(
                        <<User as ::pravel_orm::EntityTarget>::Entity as ::std::default::Default>::default()
                    )
                    .from(Column::UserId)
                    .to(<<User as ::pravel_orm::EntityTarget>::Entity as EntityTrait>::Column::Id)
                    .on_delete(sea_orm::sea_query::ForeignKeyAction::Cascade)
                    .into(),
                }
            }
        }

        impl sea_orm::Related<<User as ::pravel_orm::EntityTarget>::Entity> for Entity {
            /// Joins the other table.
            fn to() -> sea_orm::RelationDef {
                sea_orm::RelationTrait::def(&Relation::User)
            }
        }

        impl sea_orm::Related<Entity> for <User as ::pravel_orm::EntityTarget>::Entity {
            /// Joins the other table.
            fn to() -> sea_orm::RelationDef {
                sea_orm::RelationTrait::def(&Relation::User).rev()
            }
        }

        impl ::pravel_orm::SoftDelete for Entity {
            const DELETED_AT: Column = Column::DeletedAt;
        }
    };
    assert!(output.contains(&text(expected)), "{output}");
}

/// QY5 and QY6: with a delete date, the functions are the same, and their comments say what they return.
#[test]
fn queries_of_a_table_with_a_delete_date() {
    let output = entity(quote! {
        pub struct Note {
            #[primary_key]
            pub id: i64,
            #[delete_date]
            pub deleted_at: Option<ChronoDateTimeUtc>,
        }
    });
    let expected = quote! {
        #[doc = " Starts a query for the rows that match, deleted ones too: `find_not_deleted` leaves them out."]
        pub fn find(condition: impl sea_orm::sea_query::IntoCondition,) -> sea_orm::Select<Entity> {
            sea_orm::QueryFilter::filter(<Entity as EntityTrait>::find(), condition)
        }

        #[doc = " Starts a query for every row of the table, deleted ones too: `find_not_deleted` leaves them out."]
        pub fn find_all() -> sea_orm::Select<Entity> {
            <Entity as EntityTrait>::find()
        }
    };
    assert!(output.contains(&text(expected)), "{output}");
}

/// EN2: the module and the default name of the table.
#[test]
fn names_of_modules() {
    let cases = [
        ("User", "user", "user"),
        ("OrderItem", "order_item", "order_item"),
        ("HTTPLog", "http_log", "http_log"),
        ("Oauth2Token", "oauth2_token", "oauth2_token"),
        ("Type", "type", "r#type"),
        ("Gen", "gen", "r#gen"),
        ("Crate", "crate", "crate_"),
    ];
    for (name, table, module) in cases {
        assert_eq!(names::snake(name), table);
        let name = Ident::new(name, Span::call_site());
        assert_eq!(names::module(&name).to_string(), module);
    }
    let output = text(expand(
        TokenStream::new(),
        quote!(
            struct r#OrderItem {
                #[primary_key]
                id: i64,
            }
        ),
        false,
    ));
    let table = text(quote!(#[sea_orm(table_name = "order_item")]));
    assert!(output.contains(&table), "{output}");
}

/// EN3: every visibility means the same in the module.
#[test]
fn visibilities_move() {
    let cases: [(syn::Visibility, TokenStream); 8] = [
        (parse_quote!(), quote!(pub(super))),
        (parse_quote!(pub(self)), quote!(pub(super))),
        (parse_quote!(pub(super)), quote!(pub(in super::super))),
        (parse_quote!(pub(in super)), quote!(pub(in super::super))),
        (
            parse_quote!(pub(in super::super)),
            quote!(pub(in super::super::super)),
        ),
        (parse_quote!(pub(in crate::a)), quote!(pub(in crate::a))),
        (parse_quote!(pub(crate)), quote!(pub(crate))),
        (parse_quote!(pub), quote!(pub)),
    ];
    for (written, expected) in cases {
        let moved = names::deeper_visibility(&written).to_token_stream();
        assert_eq!(moved.to_string(), expected.to_string());
    }
}

/// EN3: relative paths mean the same in the module, wherever they are in a type.
#[test]
fn paths_move() {
    let cases = [
        (quote!(super::A), quote!(super::super::A)),
        (quote!(super::super::A), quote!(super::super::super::A)),
        (quote!(self::A), quote!(super::A)),
        (quote!(Option<super::A>), quote!(Option<super::super::A>)),
        (quote!((A, [self::B; 2])), quote!((A, [super::B; 2]))),
        (quote!(fn(a: self::A)), quote!(fn(a: super::A))),
        (quote!(crate::A), quote!(crate::A)),
    ];
    for (written, expected) in cases {
        assert_eq!(names::deeper(written).to_string(), expected.to_string());
    }
}

/// EN10 and EN12: the variants of `Column` and `Relation`.
#[test]
fn variants() {
    let cases = [
        (format_ident!("author_id"), "AuthorId", "Author"),
        (format_ident!("r#type"), "Type", "Type"),
        (
            format_ident!("last_edited_by"),
            "LastEditedBy",
            "LastEditedBy",
        ),
        (format_ident!("id"), "Id", "Id"),
        (format_ident!("_id"), "Id", "Id"),
        (format_ident!("__id"), "Id", "Id"),
        (format_ident!("self_id"), "SelfId", "Self_"),
        // Not in snake case.
        (format_ident!("userID"), "UserId", "UserId"),
        (format_ident!("HTTPLog_2B"), "HttpLog2b", "HttpLog2b"),
    ];
    for (field, column, relation) in cases {
        assert_eq!(names::column(&field).unwrap().to_string(), column);
        assert_eq!(names::relation(&field).unwrap().to_string(), relation);
    }
    assert!(names::column(&format_ident!("_2fa_id")).is_none());
    assert!(names::column(&format_ident!("__")).is_none());
}

/// EN4: the four derives are written once, and the others stay in their place.
#[test]
fn derives_are_not_repeated() {
    let output = entity(quote! {
        #[derive(Clone, Eq, serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        #[derive(std::fmt::Debug, sea_orm::DeriveEntityModel)]
        struct User { #[primary_key] id: i64 }
    });
    let expected = quote! {
        #[derive(Clone, Debug, PartialEq, sea_orm::DeriveEntityModel)]
        #[sea_orm(table_name = "users")]
        #[derive(Eq, serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        pub(super) struct Model
    };
    assert!(output.contains(&text(expected)), "{output}");
}

/// EN5: a schema has the name of the struct, unless the user gives another.
#[test]
fn schemas_have_the_name_of_the_struct() {
    let added = text(quote!(#[schemars(rename = "User")]));
    let with = |attributes: TokenStream| {
        let output = entity(quote!(#attributes struct User { #[primary_key] id: i64 }));
        output.contains(&added)
    };
    assert!(with(quote!(#[derive(JsonSchema)])));
    assert!(with(
        quote!(#[derive(schemars::JsonSchema)] #[serde(rename_all = "camelCase")])
    ));
    assert!(!with(quote!(#[derive(Serialize)])));
    let conditional = entity(quote! {
        #[cfg_attr(feature = "docs", derive(schemars::JsonSchema), serde(rename_all = "camelCase"))]
        struct User { #[primary_key] id: i64 }
    });
    let expected = text(quote!(#[cfg_attr(feature = "docs", schemars(rename = "User"))]));
    assert!(conditional.contains(&expected), "{conditional}");
    assert!(!with(
        quote!(#[derive(JsonSchema)] #[serde(rename = "Person")])
    ));
    assert!(!with(
        quote!(#[derive(JsonSchema)] #[schemars(rename = "Person")])
    ));
}

/// Returns the attributes that name the struct `User` in the expansion with `attributes` below `#[entity]`.
fn names_of(attributes: TokenStream) -> Vec<String> {
    let output = expand(
        quote!("users"),
        quote!(#attributes struct User { #[primary_key] id: i64 }),
        false,
    );
    let file: syn::File = syn::parse2(output).unwrap();
    let rows = file.items.into_iter().filter_map(|item| match item {
        syn::Item::Mod(module) => module.content,
        _ => None,
    });
    let row = rows
        .flat_map(|(_, items)| items)
        .find_map(|item| match item {
            syn::Item::Struct(row) => Some(row),
            _ => None,
        });
    let texts = row.unwrap().attrs.into_iter().map(|one| text(quote!(#one)));
    texts.filter(|one| one.contains("rename=")).collect()
}

/// EN5: with `#[dto]` the name is one of serde, which it derives with and without its feature `openapi`.
#[test]
fn schemas_of_a_dto_have_the_name_of_the_struct() {
    let name = text(quote!(#[serde(rename = "User")]));
    for attributes in [
        quote!(#[dto]),
        quote!(#[dto(response)]),
        quote!(#[dto(request, response)]),
        quote!(#[pravel_validation::dto(response)]),
        quote!(#[::pravel_validation::dto]),
        quote!(#[dto(response)] #[serde(rename_all = "camelCase")]),
        // One name is enough for both derives, in either order.
        quote!(#[dto(response)] #[derive(JsonSchema)]),
        quote!(#[derive(schemars::JsonSchema)] #[dto(response)]),
        quote!(#[dto(response)] #[cfg_attr(feature = "docs", derive(JsonSchema))]),
    ] {
        let label = attributes.to_string();
        assert_eq!(names_of(attributes), [name.as_str()], "{label}");
    }
}

/// EN5: the name has the condition of what writes the schema, and each condition has its own.
#[test]
fn names_of_schemas_are_conditional() {
    let output = names_of(quote! {
        #[cfg_attr(feature = "api", dto(response), serde(rename_all = "camelCase"))]
        #[cfg_attr(not(feature = "api"), derive(JsonSchema))]
    });
    let expected = [
        text(quote!(#[cfg_attr(feature = "api", serde(rename = "User"))])),
        text(quote!(#[cfg_attr(not(feature = "api"), schemars(rename = "User"))])),
    ];
    assert_eq!(output, expected);
    let always = names_of(quote!(#[derive(JsonSchema)] #[cfg_attr(test, dto(response))]));
    assert_eq!(always, [text(quote!(#[schemars(rename = "User")]))]);
}

/// EN5: nothing is added to the name that the user gives below `#[dto]`, also under a condition.
#[test]
fn a_name_of_the_user_stays() {
    for own in [
        quote!(#[serde(rename = "Person")]),
        quote!(#[schemars(rename = "Person")]),
        quote!(#[cfg_attr(feature = "docs", schemars(rename = "Person"))]),
    ] {
        let expected = [text(own.clone())];
        assert_eq!(names_of(quote!(#[dto(response)] #own)), expected);
        assert_eq!(names_of(quote!(#own #[dto(response)])), expected);
    }
    assert!(names_of(quote!(#[derive(Serialize)] #[other(dto)])).is_empty());
}

/// EN5: the name of a raw identifier has no `r#`.
#[test]
fn a_raw_name_is_written_without_its_mark() {
    let output = entity(quote!(
        #[dto(response)]
        struct r#type {
            #[primary_key]
            id: i64,
        }
    ));
    let name = text(quote!(#[serde(rename = "type")]));
    assert!(output.contains(&name), "{output}");
}

/// EN6: the settings of the struct are one attribute, with and without commas at their ends.
#[test]
fn settings_are_joined() {
    let output = entity(quote! {
        #[sea_orm(comment = "People",)]
        #[sea_orm()]
        #[sea_orm(schema_name = "app")]
        struct User { #[primary_key] id: i64 }
    });
    let expected =
        quote!(#[sea_orm(table_name = "users", comment = "People", schema_name = "app")]);
    assert!(output.contains(&text(expected)), "{output}");
}

/// EN7: `hooks` leaves out one implementation and changes nothing else.
#[test]
fn hooks_leave_out_the_behavior() {
    let item = quote!(
        struct User {
            #[primary_key]
            id: i64,
        }
    );
    let behavior = text(quote!(impl sea_orm::ActiveModelBehavior for ActiveModel {}));
    let with = entity(item.clone());
    let without = text(expand(quote!("users", hooks), item, false));
    assert!(with.contains(&behavior), "{with}");
    assert_eq!(with.replace(&behavior, ""), without);
}

/// EN13 and EN14: `Related` is left out when it would be ambiguous, also when the target is the struct itself.
#[test]
fn ambiguous_relations_are_not_related() {
    let output = entity(quote! {
        struct Category {
            #[primary_key] id: i64,
            #[belongs_to(User)] author_id: i64,
            #[belongs_to(User)] editor_id: i64,
            #[belongs_to(Category)] parent_id: Option<i64>,
            #[belongs_to(self::Category)] root_id: Option<i64>,
            #[belongs_to(super::Team)] team_id: i64,
        }
    });
    assert_eq!(output.matches("Related").count(), 2, "{output}");
    let team = quote!(sea_orm::Related<<super::super::Team as ::pravel_orm::EntityTarget>::Entity>);
    assert!(output.contains(&text(team)), "{output}");
}

/// A target that is an entity is written as it is, which is what works for one of another crate.
#[test]
fn entities_are_written_directly() {
    let output = entity(quote! {
        struct Note { #[primary_key] id: i64, #[belongs_to(user::Entity)] user_id: i64 }
    });
    for expected in [
        quote!(impl sea_orm::Related<user::Entity> for Entity),
        quote!(impl sea_orm::Related<Entity> for user::Entity),
        quote!(.to(<user::Entity as EntityTrait>::Column::Id)),
    ] {
        assert!(output.contains(&text(expected)), "{output}");
    }
}

/// `related = false` leaves out both `Related` of a field and nothing else, and lets another field to the table have
/// its own.
#[test]
fn related_can_be_left_out() {
    let output = entity(quote! {
        struct Team {
            #[primary_key] id: i64,
            #[belongs_to(User, related = false, on_delete = SetNull)] leader_id: Option<i64>,
            #[belongs_to(User)] coach_id: i64,
            #[belongs_to(Team, related = false)] parent_id: Option<i64>,
        }
    });
    assert_eq!(output.matches("sea_orm::Related<").count(), 2, "{output}");
    assert_eq!(
        output.matches("def(&Relation::Coach)").count(),
        2,
        "{output}"
    );
    let leader = text(quote!(.on_delete(sea_orm::sea_query::ForeignKeyAction::SetNull)));
    assert!(output.contains(&leader), "{output}");
}

/// A `#[cfg]` on a field is on what is written for its attributes.
#[test]
fn conditions_of_fields_are_carried() {
    let output = entity(quote! {
        struct Note {
            #[primary_key] id: i64,
            #[cfg(unix)] #[belongs_to(User)] user_id: i64,
            #[cfg(unix)] #[delete_date] deleted_at: Option<Time>,
        }
    });
    let condition = text(quote!(#[cfg(unix)]));
    // The two fields, their checks and their constants; the variant, its join and two `Related`; `SoftDelete` and
    // `find_not_deleted`.
    assert_eq!(output.matches(&condition).count(), 12, "{output}");
}

/// A `#[cfg]` on the struct is on everything that it becomes.
#[test]
fn conditions_are_on_every_item() {
    let output = entity(quote!(
        #[cfg(unix)]
        struct User {
            #[primary_key]
            id: i64,
        }
    ));
    let condition = text(quote!(#[cfg(unix)]));
    assert_eq!(output.matches(&condition).count(), 3, "{output}");
}

/// EN18: all errors are reported, and the struct stays without what needs the macro. The derives stay with their
/// attributes.
#[test]
fn errors_are_reported_together() {
    let output = text(expand(
        quote!("", hook),
        quote! {
            /// One user.
            #[derive(Serialize)]
            #[serde(rename_all = "camelCase")]
            pub struct User {
                /// The name.
                #[unique(1)]
                #[serde(skip)]
                pub name: super::Name,
            }
        },
        false,
    ));
    assert_eq!(output.matches("compile_error").count(), 4, "{output}");
    let plain = quote! {
        #[derive(Clone, Debug, PartialEq)]
        /// One user.
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        pub struct User {
            /// The name.
            #[serde(skip)]
            pub name: super::Name,
        }
    };
    assert!(output.ends_with(&text(plain)), "{output}");
}
