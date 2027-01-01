//! Unit tests of `#[repository]` on token streams.

use proc_macro2::TokenStream;
use quote::quote;

use crate::repository::expand;

/// Returns the text of tokens without spaces, since `<<` and `< <` are the same to the compiler.
fn text(tokens: TokenStream) -> String {
    tokens.to_string().split_whitespace().collect()
}

/// Expands `#[repository(User, MainDb)]` on `item` and returns the text.
fn repository(item: TokenStream) -> String {
    text(expand(quote!(User, MainDb), item))
}

/// Asserts that `output` has each of `parts`.
fn has(output: &str, parts: &[TokenStream]) {
    for part in parts {
        assert!(output.contains(&text(part.clone())), "{part}\n\n{output}");
    }
}

/// Returns how many errors `output` has.
fn errors(output: &str) -> usize {
    output.matches("compile_error!").count()
}

/// RP1, RP6, RP13: the expansion of section 4 of the spec.
#[test]
fn a_block_becomes_a_class() {
    let output = repository(quote! {
        /// The users.
        #[must_use]
        impl UsersRepository {
            const PAGE: u64 = 20;
            /// Returns all.
            pub async fn all() -> Result<Vec<User>> { self.find_all().await }
            fn page() -> u64 { Self::PAGE }
        }
    });
    let expected = quote! {
        /// The users.
        pub struct UsersRepository<__PravelConnection = ::pravel_orm::sea_orm::DatabaseConnection> {
            __pravel_inner: ::pravel_orm::Repository<User, MainDb, __PravelConnection>,
        }

        impl<__PravelConnection> ::std::ops::Deref for UsersRepository<__PravelConnection> {
            type Target = ::pravel_orm::Repository<User, MainDb, __PravelConnection>;

            /// Returns the repository with the methods that every table has.
            fn deref(&self) -> &Self::Target {
                &self.__pravel_inner
            }
        }

        impl<__PravelConnection> ::std::convert::From<
            ::pravel_orm::Repository<User, MainDb, __PravelConnection>
        > for UsersRepository<__PravelConnection> {
            /// Adds the methods of this class to a repository.
            fn from(
                __pravel_inner: ::pravel_orm::Repository<User, MainDb, __PravelConnection>
            ) -> Self {
                Self { __pravel_inner }
            }
        }

        impl ::pravel::Injectable for UsersRepository {
            type Dependencies = (::std::sync::Arc<::pravel_orm::Database<MainDb>>,);

            /// Takes the connection of the database. Never fails.
            async fn inject((__pravel_database,): Self::Dependencies) -> ::pravel::Result<Self> {
                ::std::result::Result::Ok(Self {
                    __pravel_inner: ::pravel_orm::Database::<MainDb>::repository::<User>(&__pravel_database),
                })
            }
        }

        impl UsersRepository {
            /// Returns this repository inside `tx` (`manager.withRepository`). All its queries run in the transaction.
            #[allow(dead_code)]
            pub fn with_transaction<'__pravel>(
                &self,
                tx: &'__pravel ::pravel_orm::Transaction<MainDb>,
            ) -> UsersRepository<::pravel_orm::sea_orm::DatabaseExecutor<'__pravel>> {
                UsersRepository {
                    __pravel_inner: ::pravel_orm::Repository::with_transaction(&self.__pravel_inner, tx),
                }
            }
        }

        #[must_use]
        impl<__PravelConnection: ::pravel_orm::sea_orm::ConnectionTrait> UsersRepository<__PravelConnection> {
            const PAGE: u64 = 20;
            /// Returns all.
            pub async fn all(&self) -> Result<Vec<User>> { self.find_all().await }
            fn page() -> u64 { Self::PAGE }
        }
    };
    assert_eq!(output, text(expected));
}

/// RP1, RP8: `soft_delete` changes the repository and how it is created.
#[test]
fn soft_delete() {
    let output = text(expand(
        quote!(crate::Note, crate::db::MainDb, soft_delete,),
        quote!(
            impl Notes {}
        ),
    ));
    has(
        &output,
        &[
            quote!(__pravel_inner: ::pravel_orm::SoftDeleteRepository<crate::Note, crate::db::MainDb, __PravelConnection>),
            quote!(
                ::pravel_orm::Database::<crate::db::MainDb>::soft_delete_repository::<crate::Note>(
                    &__pravel_database
                )
            ),
        ],
    );
    assert!(!output.contains("orm::Repository<"), "{output}");
    assert_eq!(errors(&output), 0);
}

/// RP2: conditions and lint levels go on all six items, and an `#[expect]` as `#[allow]` on the generated ones. The
/// doc comment is on the class only.
#[test]
fn attributes_of_the_block() {
    let output = repository(quote! {
        /// The users.
        #[cfg(unix)]
        #[allow(clippy::a)]
        #[expect(clippy::b, reason = "text")]
        #[cfg_attr(unix, inline)]
        impl Users {}
    });
    assert_eq!(output.matches("#[cfg(unix)]").count(), 6);
    assert_eq!(output.matches("#[allow(clippy::a)]").count(), 6);
    assert_eq!(
        output
            .matches(r#"#[allow(clippy::b,reason="text")]"#)
            .count(),
        5
    );
    assert_eq!(
        output
            .matches(r#"#[expect(clippy::b,reason="text")]"#)
            .count(),
        1
    );
    assert_eq!(output.matches("#[cfg_attr(unix,inline)]").count(), 1);
    assert_eq!(output.matches("Theusers.").count(), 1);
}

/// RP14: every wrong item is reported, also behind a condition, and the others are expanded.
#[test]
fn wrong_items_are_left_out() {
    let output = repository(quote! {
        #[injectable]
        #[pravel::controller("x")]
        impl Users {
            fn constructor(cache: Cache);
            #[cfg(test)]
            fn new() -> Self { Self }
            pub async fn find_by_email(email: &str) -> Result<User>;
            #[misspelt]
            pub async fn all() -> Result<Vec<User>> { self.find_all().await }
        }
    });
    assert_eq!(errors(&output), 5, "{output}");
    has(
        &output,
        &[
            quote!(#[misspelt] pub async fn all(&self)),
            quote!(pub struct Users<),
        ],
    );
    // The messages name the attributes too.
    let class = output
        .split_once("pubstruct")
        .map_or("", |(_, class)| class);
    for gone in [
        "cache:Cache",
        "fnnew",
        "find_by_email",
        "#[injectable]",
        "controller(",
    ] {
        assert!(!class.contains(gone), "{gone}\n{output}");
    }
}

/// RP14, RP-X1, RP-X2, RP-X5: with wrong arguments or a wrong name there is an empty class that can be injected, and
/// no method.
#[test]
fn a_stand_in() {
    let block = quote!(
        /// The users.
        #[cfg(unix)]
        impl Users {
            fn all() {
                self.find_all()
            }
        }
    );
    let stand_in = [
        quote!(
            /** The users. */
            #[cfg(unix)]
            pub struct Users {}
        ),
        quote!(#[cfg(unix)] impl ::pravel::Injectable for Users),
    ];
    for (arguments, count) in [
        (quote!(), 1),
        (quote!(User), 1),
        (quote!(soft_delete), 1),
        (quote!(User, soft_delete), 1),
        (quote!(User, MainDb, hidden), 1),
        (quote!(User, MainDb, soft_delete, A, B), 2),
        (quote!(User = 1), 1),
        (quote!("users", MainDb), 1),
    ] {
        let output = text(expand(arguments.clone(), block.clone()));
        assert_eq!(errors(&output), count, "{arguments}: {output}");
        assert!(output.contains(&text(stand_in[1].clone())), "{output}");
        assert!(!output.contains("fnall"), "{output}");
    }
    for (block, count) in [
        (quote!(impl a::Users {}), 1),
        (quote!(impl Users<User> {}), 1),
        (
            quote!(
                impl<T> Users {}
            ),
            1,
        ),
        (
            quote!(
                impl<T> Users<T> where T: Copy {}
            ),
            3,
        ),
    ] {
        let output = repository(block.clone());
        assert_eq!(errors(&output), count, "{block}: {output}");
        has(
            &output,
            &[quote!(
                pub struct Users {}
            )],
        );
    }
}

/// RP-X3, RP-X4 and what has no name: only errors, and the item when it is not a block.
#[test]
fn no_class() {
    for (item, count) in [
        (
            quote!(
                pub struct Users;
            ),
            1,
        ),
        (
            quote!(
                fn users() {}
            ),
            1,
        ),
        (
            quote!(
                use a::b;
            ),
            1,
        ),
        (quote!(impl), 1),
        (quote!(), 1),
    ] {
        let output = repository(item.clone());
        assert_eq!(errors(&output), count, "{item}: {output}");
        assert!(output.ends_with(&text(item)), "{output}");
    }
    for item in [
        quote!(impl OnModuleInit for Users {}),
        quote!(impl &Users {}),
        quote!(
            impl (A, B) {}
        ),
        quote!(impl self {}),
        quote!(impl super {}),
        quote!(impl crate {}),
        quote!(impl Self {}),
        quote!(impl a::super {}),
    ] {
        let output = repository(item.clone());
        assert_eq!(errors(&output), 1, "{item}: {output}");
        assert!(!output.contains("struct"), "{output}");
    }
}

/// A `macro_rules!` may give the name as a type.
#[test]
fn a_name_from_a_macro() {
    let name = proc_macro2::Group::new(proc_macro2::Delimiter::None, quote!(Users));
    let output = repository(quote!(impl #name {}));
    assert_eq!(errors(&output), 0, "{output}");
}
