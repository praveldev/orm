//! `#[repository]`: a class around a `Repository`, with the methods of the user for every connection.

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::{
    Attribute, ImplItem, Item, ItemImpl, Signature, Token, Type, Visibility,
    parse::{Parse, ParseStream, Parser},
    parse_quote, parse_quote_spanned,
    punctuated::Punctuated,
};

use crate::{errors::Errors, names, receiver::add_receiver};

/// The lifecycle hooks. In the block of a repository they would be called for a transaction too.
const LIFECYCLE: [&str; 5] = [
    "on_module_init",
    "on_application_bootstrap",
    "on_module_destroy",
    "before_application_shutdown",
    "on_application_shutdown",
];

/// What the arguments say.
struct Arguments {
    /// The row or the entity.
    target: Type,
    /// The marker of the database.
    database: Type,
    /// Whether deleted rows are hidden.
    soft_delete: bool,
}

/// A function without a body.
struct Declaration(Signature);

impl Parse for Declaration {
    /// Reads the attributes, the visibility, the signature and the semicolon.
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.call(Attribute::parse_outer)?;
        input.parse::<Visibility>()?;
        let signature = input.parse()?;
        input.parse::<Token![;]>()?;
        Ok(Self(signature))
    }
}

/// Expands `#[repository]`. A wrong item is left out. With wrong arguments, or a wrong name of the class, only an empty
/// class is written, so that its name exists.
pub fn expand(arguments: TokenStream, item: TokenStream) -> TokenStream {
    let mut errors = Errors::default();
    let mut block = match syn::parse2::<Item>(item.clone()) {
        Ok(Item::Impl(block)) => block,
        other => {
            match other {
                Ok(other) => {
                    let message = "`#[repository]` goes on a block that declares the class: `impl UsersRepository { .. }`";
                    errors.push(names::name_of(&other), message);
                }
                Err(error) => errors.add(error),
            }
            return quote!(#errors #item);
        }
    };
    if let Some((_, path, _)) = &block.trait_ {
        let message = "`#[repository]` goes on the block with the methods. For a lifecycle hook, write \
                       `#[injectable]` here";
        errors.push(path, message);
        return quote!(#errors);
    }
    let arguments = read_arguments(arguments, &mut errors);
    let Some((name, is_plain)) = read_name(&block, &mut errors) else {
        return quote!(#errors);
    };
    check_attributes(&mut block, &mut errors);
    block
        .items
        .retain(|item| check_item(item, &name, &mut errors));
    let class = match arguments {
        Some(arguments) if is_plain => write(block, &name, &arguments),
        _ => write_stand_in(&block, &name),
    };
    quote!(#errors #class)
}

/// Reads the arguments. Returns `None` when they are wrong, which is reported.
fn read_arguments(arguments: TokenStream, errors: &mut Errors) -> Option<Arguments> {
    let message = "`#[repository]` takes the row, the marker of the database and `soft_delete`: \
                   `#[repository(User, MainDb, soft_delete)]`";
    let missing = "the marker of the database is missing: `#[repository(User, MainDb)]`";
    let parser = Punctuated::<Type, Token![,]>::parse_terminated;
    let mut types = match parser.parse2(arguments) {
        Ok(types) => types.into_iter(),
        Err(error) => {
            errors.add(syn::Error::new(error.span(), message));
            return None;
        }
    };
    let is_option = |ty: &Type| matches!(ty, Type::Path(path) if path.path.is_ident("soft_delete"));
    let Some(target) = types.next() else {
        errors.add(syn::Error::new(Span::call_site(), message));
        return None;
    };
    if is_option(&target) {
        errors.push(target, message);
        return None;
    }
    let database = match types.next() {
        Some(database) if !is_option(&database) => database,
        found => {
            errors.push(found.unwrap_or(target), missing);
            return None;
        }
    };
    let option = types.next();
    let wrong = option.iter().filter(|ty| !is_option(ty)).cloned();
    let wrong: Vec<_> = wrong.chain(types).collect();
    for ty in &wrong {
        errors.push(ty, message);
    }
    wrong.is_empty().then_some(Arguments {
        target,
        database,
        soft_delete: option.is_some(),
    })
}

/// Returns the name of the class, and whether it is written as it must be, which is reported otherwise. Returns `None`
/// when there is no name that a class can have.
fn read_name(block: &ItemImpl, errors: &mut Errors) -> Option<(Ident, bool)> {
    let message =
        "`#[repository]` declares the class here, so write its plain name: `impl UsersRepository`";
    let mut ty = &*block.self_ty;
    // What a `macro_rules!` has read as a type.
    while let Type::Group(group) = ty {
        ty = &group.elem;
    }
    let path = match ty {
        Type::Path(path) if path.qself.is_none() => Some(&path.path),
        _ => None,
    };
    let generics = &block.generics;
    let is_generic = generics.lt_token.is_some();
    let is_plain = path.is_some_and(|path| path.get_ident().is_some());
    if !is_plain {
        errors.push(ty, message);
    }
    if is_generic {
        errors.push(generics, message);
    }
    if let Some(clause) = &generics.where_clause {
        errors.push(clause, message);
    }
    let is_plain = is_plain && !is_generic && generics.where_clause.is_none();
    let name = &path?.segments.last()?.ident;
    // A path may be `self`, `super`, `crate` or `Self`, which are no names.
    let name = syn::parse2::<Ident>(name.to_token_stream()).ok();
    if name.is_none() && is_plain {
        errors.push(ty, message);
    }
    Some((name?, is_plain))
}

/// Reports and removes the attributes of other classes on the block.
fn check_attributes(block: &mut ItemImpl, errors: &mut Errors) {
    block.attrs.retain(|attribute| {
        let last = attribute.path().segments.last();
        let Some(name) = last.map(|last| last.ident.to_string()) else {
            return true;
        };
        if name != "injectable" && name != "controller" {
            return true;
        }
        let message =
            format!("`#[repository]` already makes the class injectable. Remove `#[{name}]`");
        errors.push(attribute, message);
        false
    });
}

/// Tells whether an item of the block of `class` stays, and reports one that does not.
fn check_item(item: &ImplItem, class: &Ident, errors: &mut Errors) -> bool {
    let (signature, has_body) = match item {
        ImplItem::Fn(method) => (method.sig.clone(), true),
        // This is how syn gives a function without a body. Anything else is left to the compiler.
        ImplItem::Verbatim(tokens) => match syn::parse2::<Declaration>(tokens.clone()) {
            Ok(Declaration(signature)) => (signature, false),
            Err(_) => return true,
        },
        _ => return true,
    };
    let name = &signature.ident;
    let message = if LIFECYCLE.iter().any(|hook| name == hook) {
        format!(
            "write a lifecycle hook in a block of its own: `#[injectable] impl {class} {{ async fn {name}() .. }}`"
        )
    } else if name == "constructor" || name == "new" {
        "a repository has no other dependencies, because they would stay outside its transactions. Take them and this \
         repository in a service"
            .to_owned()
    } else if !has_body {
        "a method of a repository has a body: no query is derived from its name".to_owned()
    } else {
        return true;
    };
    errors.push(name, message);
    false
}

/// Returns the attributes of the block that every generated item has too: `#[cfg]` and `#[allow]`. An `#[expect]`
/// becomes `#[allow]`, because what it expects is in the block of the user.
fn shared_attributes(block: &ItemImpl) -> Vec<Attribute> {
    block
        .attrs
        .iter()
        .filter_map(|attribute| {
            let path = attribute.path();
            if path.is_ident("expect") {
                let list = attribute.meta.require_list().ok()?;
                let lints = &list.tokens;
                return Some(parse_quote!(#[allow(#lints)]));
            }
            (path.is_ident("cfg") || path.is_ident("allow")).then(|| attribute.clone())
        })
        .collect()
}

/// Writes the class, how it is created, and the block of the user for every connection.
fn write(mut block: ItemImpl, name: &Ident, arguments: &Arguments) -> TokenStream {
    let Arguments {
        target, database, ..
    } = arguments;
    let (repository, create) = if arguments.soft_delete {
        (
            quote!(::pravel_orm::SoftDeleteRepository),
            quote!(soft_delete_repository),
        )
    } else {
        (quote!(::pravel_orm::Repository), quote!(repository))
    };
    let shared = shared_attributes(&block);
    let shared = quote!(#(#shared)*);
    let docs: Vec<_> = block
        .attrs
        .extract_if(.., |attribute| attribute.path().is_ident("doc"))
        .collect();
    let inner = quote!(#repository<#target, #database, __PravelConnection>);
    // An error about the class, such as a second one, is shown at its name.
    let class = quote_spanned! {name.span()=>
        pub struct #name<__PravelConnection = ::pravel_orm::sea_orm::DatabaseConnection> {
            __pravel_inner: #inner,
        }
    };
    for item in &mut block.items {
        if let ImplItem::Fn(method) = item {
            add_receiver(method);
        }
    }
    block.generics = parse_quote!(<__PravelConnection: ::pravel_orm::sea_orm::ConnectionTrait>);
    block.self_ty = parse_quote_spanned!(name.span()=> #name<__PravelConnection>);
    quote! {
        #(#docs)*
        #shared
        #class

        #shared
        impl<__PravelConnection> ::std::ops::Deref for #name<__PravelConnection> {
            type Target = #inner;

            /// Returns the repository with the methods that every table has.
            fn deref(&self) -> &Self::Target {
                &self.__pravel_inner
            }
        }

        #shared
        impl<__PravelConnection> ::std::convert::From<#inner> for #name<__PravelConnection> {
            /// Adds the methods of this class to a repository.
            fn from(__pravel_inner: #inner) -> Self {
                Self { __pravel_inner }
            }
        }

        #shared
        impl ::pravel::Injectable for #name {
            type Dependencies = (::std::sync::Arc<::pravel_orm::Database<#database>>,);

            /// Takes the connection of the database. Never fails.
            async fn inject((__pravel_database,): Self::Dependencies) -> ::pravel::Result<Self> {
                ::std::result::Result::Ok(Self {
                    __pravel_inner: ::pravel_orm::Database::<#database>::#create::<#target>(&__pravel_database),
                })
            }
        }

        #shared
        impl #name {
            /// Returns this repository inside `tx` (`manager.withRepository`). All its queries run in the transaction.
            #[allow(dead_code)]
            pub fn with_transaction<'__pravel>(
                &self,
                tx: &'__pravel ::pravel_orm::Transaction<#database>,
            ) -> #name<::pravel_orm::sea_orm::DatabaseExecutor<'__pravel>> {
                #name {
                    __pravel_inner: ::pravel_orm::Repository::with_transaction(&self.__pravel_inner, tx),
                }
            }
        }

        #block
    }
}

/// Writes an empty class for a block with a mistake, so that modules and constructors that name it have no second
/// error.
fn write_stand_in(block: &ItemImpl, name: &Ident) -> TokenStream {
    let shared = shared_attributes(block);
    let docs = block
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("doc"))
        .map(ToTokens::to_token_stream);
    quote! {
        #(#docs)*
        #(#shared)*
        pub struct #name {}

        #(#shared)*
        impl ::pravel::Injectable for #name {
            type Dependencies = ();

            /// Is never called, since the program does not compile.
            async fn inject((): Self::Dependencies) -> ::pravel::Result<Self> {
                ::std::future::pending().await
            }
        }
    }
}
