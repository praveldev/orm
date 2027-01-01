//! Unit tests of `#[column(..)]` and of the constants for columns, on token streams.

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::{ToTokens, quote};

use crate::expand::expand;

/// Returns the text of tokens without spaces between them; those inside of texts stay.
fn text(tokens: TokenStream) -> String {
    let texts = tokens.into_iter().map(|token| match token {
        TokenTree::Group(group) => {
            let (open, close) = match group.delimiter() {
                Delimiter::Parenthesis => ("(", ")"),
                Delimiter::Brace => ("{", "}"),
                Delimiter::Bracket => ("[", "]"),
                Delimiter::None => ("", ""),
            };
            format!("{open}{}{close}", text(group.stream()))
        }
        token => token.to_string(),
    });
    texts.collect()
}

/// Expands an entity that has the field `value` of the type `ty` with `attributes`.
fn entity(attributes: &TokenStream, ty: &TokenStream) -> TokenStream {
    let item = quote! {
        struct User {
            #[primary_key]
            id: i64,
            #attributes
            value: #ty,
        }
    };
    expand(quote!("users"), item, false)
}

/// Returns the messages of the errors that are reported for `attributes` on a field of the type `ty`.
fn errors_of(attributes: &TokenStream, ty: &TokenStream) -> Vec<String> {
    let file: syn::File = syn::parse2(entity(attributes, ty)).unwrap();
    let macros = file.items.into_iter().filter_map(|item| match item {
        syn::Item::Macro(call) => Some(call.mac),
        _ => None,
    });
    macros
        .map(|call| call.parse_body::<syn::LitStr>().unwrap().value())
        .collect()
}

/// Returns the attributes of the field `value` in the module.
fn field(attributes: &TokenStream, ty: &TokenStream) -> String {
    let output = entity(attributes, ty);
    let file: syn::File = syn::parse2(output.clone()).unwrap();
    let modules = file.items.into_iter().filter_map(|item| match item {
        syn::Item::Mod(module) => module.content,
        _ => None,
    });
    let row = modules
        .flat_map(|(_, items)| items)
        .find_map(|item| match item {
            syn::Item::Struct(row) => Some(row),
            _ => None,
        });
    let row = row.unwrap_or_else(|| panic!("{output}"));
    let field = row.fields.iter().nth(1).unwrap();
    text(field.attrs.iter().map(ToTokens::to_token_stream).collect())
}

/// Checks that `#[column(..)]` with `written` becomes `#[sea_orm(..)]` with `expected`.
fn becomes(written: TokenStream, ty: TokenStream, expected: TokenStream) {
    let output = field(&quote!(#[column(#written)]), &ty);
    assert_eq!(output, text(quote!(#[sea_orm(#expected)])));
}

/// Checks that `#[column(..)]` with `written` gives one error, which begins with `message`.
fn fails(written: TokenStream, ty: TokenStream, message: &str) {
    let errors = errors_of(&quote!(#[column(#written)]), &ty);
    assert_eq!(errors.len(), 1, "{written}: {errors:?}");
    assert!(errors[0].starts_with(message), "{written}: {errors:?}");
}

/// CL1: each row of the table in section 13.2 of the spec.
#[test]
fn settings_become_those_of_sea_orm() {
    let n = "String(sea_orm::sea_query::StringLen::N(40))";
    let ty = || quote!(Status);
    becomes(
        quote!(name = "full_name"),
        ty(),
        quote!(column_name = "full_name"),
    );
    becomes(quote!(type = "text"), ty(), quote!(column_type = "Text"));
    becomes(
        quote!(type = "char(3)"),
        ty(),
        quote!(column_type = "Char(Some(3))"),
    );
    becomes(quote!(type = "varchar(40)"), ty(), quote!(column_type = #n));
    becomes(
        quote!(type = "decimal(16, 4)"),
        ty(),
        quote!(column_type = "Decimal(Some((16, 4)))"),
    );
    becomes(
        quote!(type = "jsonb"),
        ty(),
        quote!(column_type = "JsonBinary"),
    );
    becomes(quote!(default = 0), ty(), quote!(default_value = 0));
    becomes(
        quote!(default = "draft"),
        ty(),
        quote!(default_value = "draft"),
    );
    becomes(quote!(default = ""), ty(), quote!(default_value = ""));
    becomes(quote!(comment = "All"), ty(), quote!(comment = "All"));
    becomes(quote!(index), ty(), quote!(indexed));
    becomes(quote!(unique = "place"), ty(), quote!(unique_key = "place"));
    becomes(
        quote!(renamed_from = "old"),
        ty(),
        quote!(renamed_from = "old"),
    );
}

/// CL1 and CL2: several settings are one attribute in their order and place, a comma may end them, and none leave
/// nothing.
#[test]
fn settings_are_one_attribute() {
    becomes(
        quote!(index, type = "text", name = "n",),
        quote!(String),
        quote!(indexed, column_type = "Text", column_name = "n"),
    );
    becomes(
        quote!(r#type = "text"),
        quote!(String),
        quote!(column_type = "Text"),
    );
    for empty in [quote!(#[column]), quote!(#[column()])] {
        assert_eq!(field(&empty, &quote!(String)), "");
    }
    let output = field(
        &quote!(#[serde(skip)] #[column(index)] #[sea_orm(extra = "x")]),
        &quote!(String),
    );
    let expected = quote!(#[serde(skip)] #[sea_orm(indexed)] #[sea_orm(extra = "x")]);
    assert_eq!(output, text(expected));
}

/// CL2: what a `macro_rules!` puts in is in a group without brackets.
#[test]
fn values_of_macro_rules_are_read() {
    let group = |tokens| TokenTree::Group(Group::new(Delimiter::None, tokens));
    let (value, word, call) = (group(quote!("n")), group(quote!(-1)), group(quote!(now())));
    becomes(
        quote!(name = #value),
        quote!(i64),
        quote!(column_name = "n"),
    );
    becomes(
        quote!(default = #word),
        quote!(i64),
        quote!(default_value = -1),
    );
    let sql = "sea_orm::sea_query::Expr::cust(\"now()\")";
    becomes(
        quote!(default = #call),
        quote!(i64),
        quote!(default_expr = #sql),
    );
    let setting = group(quote!(name = "n"));
    becomes(
        quote!(#setting, index),
        quote!(i64),
        quote!(column_name = "n", indexed),
    );
    let nested = group(quote!(#value));
    becomes(quote!(default = sql(#nested)), quote!(i64), {
        let sql = "sea_orm::sea_query::Expr::cust(\"n\")";
        quote!(default_expr = #sql)
    });
}

/// CL2 and CL3: every mistake is an error of its own.
#[test]
fn mistakes_are_reported_together() {
    let written = quote!(#[column(nmae = "a", type = "txet", default = 1, index = 2,, index)]);
    let errors = errors_of(&written, &quote!(String));
    assert_eq!(errors.len(), 6, "{errors:?}");
    assert!(errors[0].starts_with("there is no setting `nmae`: `#[column]` takes `name`, `type`"));
    assert!(errors[1].starts_with("the type of the field gives"));
    assert_eq!(errors[2], "the default of `String` is a text");
    assert_eq!(errors[3], "`index` takes no value");
    assert!(errors[4].starts_with("write a setting with its name"));
    assert_eq!(errors[5], "`index` is written twice");
}

/// CL4 and CL5: the texts of `type`, and the fields that can have them.
#[test]
fn types() {
    let varchar = "String(sea_orm::sea_query::StringLen::N(40))";
    let decimal = "Decimal(Some((16, 4)))";
    let cases = [
        ("varchar( 40 )", quote!(String), varchar),
        (" varchar (40) ", quote!(Option<String>), varchar),
        ("text", quote!(std::string::String), "Text"),
        ("char(1)", quote!(Option<String>), "Char(Some(1))"),
        ("decimal(16,4)", quote!(Decimal), decimal),
        ("decimal(16, 4)", quote!(Option<BigDecimal>), decimal),
        ("decimal(4, 4)", quote!(Decimal), "Decimal(Some((4, 4)))"),
        ("jsonb", quote!(Option<Json>), "JsonBinary"),
        ("jsonb", quote!(Settings), "JsonBinary"),
        ("text", quote!(Option<super::Status>), "Text"),
        ("char(3)", quote!(Vec<String>), "Char(Some(3))"),
    ];
    for (written, ty, expected) in cases {
        becomes(quote!(type = #written), ty, quote!(column_type = #expected));
    }
    for written in [
        "txet",
        "TEXT",
        "varchar",
        "char",
        "decimal",
        "decimal(16)",
        "text(3)",
        "varchar(40",
        "varchar(a)",
        "varchar(+4)",
        "varchar(-1)",
        "varchar()",
        "varchar(1, 2)",
        "varchar(40)x",
        "jsonb[]",
    ] {
        fails(
            quote!(type = #written),
            quote!(String),
            "the type of the field gives",
        );
    }
    let other = quote!(Status);
    fails(
        quote!(type = "varchar(0)"),
        other.clone(),
        "a length begins at 1",
    );
    fails(
        quote!(type = "char(0)"),
        other.clone(),
        "a length begins at 1",
    );
    fails(
        quote!(type = "decimal(0, 0)"),
        other.clone(),
        "a precision begins at 1",
    );
    fails(
        quote!(type = "decimal(4, 16)"),
        other,
        "the scale is larger than the precision",
    );
}

/// CL5: a type that does not fit names the field and the text.
#[test]
fn types_that_do_not_fit() {
    for (written, ty, name) in [
        ("text", quote!(i64), "i64"),
        ("text", quote!(Option<bool>), "bool"),
        ("decimal(16, 4)", quote!(f64), "f64"),
        ("decimal(16, 4)", quote!(String), "String"),
        ("varchar(40)", quote!(Decimal), "Decimal"),
        ("text", quote!(Json), "Json"),
        ("jsonb", quote!(String), "String"),
    ] {
        let message = format!(
            "a field of type `{name}` cannot be stored as `{written}`: remove `type`, or change the type of the field"
        );
        fails(quote!(type = #written), ty, &message);
    }
}

/// CL6: a number for an exact type keeps its digits, or is an error that has the exact form.
#[test]
fn numbers_keep_their_digits() {
    for (value, ty) in [
        (quote!(123456789012.345), quote!(Decimal)),
        (quote!(-0.000123456789012345), quote!(Decimal)),
        (quote!(1.500000000000000000), quote!(BigDecimal)),
        (quote!(1.5e20), quote!(BigDecimal)),
        (quote!(1234567890123456789_i64), quote!(Decimal)),
        (quote!(12345678901234567890.123456789), quote!(f64)),
    ] {
        becomes(quote!(default = #value), ty, quote!(default_value = #value));
    }
    for (value, ty, exact) in [
        (
            quote!(12345678901234567890.123456789),
            quote!(Decimal),
            "15 digits, and `Decimal` is exact: write `default = sql(\"12345678901234567890.123456789\")`",
        ),
        (
            quote!(-1_234_567.890_123_456_f64),
            quote!(Option<BigDecimal>),
            "15 digits, and `BigDecimal` is exact: write `default = sql(\"-1234567.890123456\")`",
        ),
        (
            quote!(1.2345678_f32),
            quote!(Decimal),
            "6 digits, and `Decimal` is exact: write `default = sql(\"1.2345678\")`",
        ),
        (
            quote!(1234567890123456789_f64),
            quote!(Decimal),
            "15 digits, and `Decimal` is exact: write `default = sql(\"1234567890123456789\")`",
        ),
    ] {
        let message = format!("this number is passed on as a float, which keeps {exact}");
        fails(quote!(default = #value), ty, &message);
    }
}

/// CL6: the values that fit each type.
#[test]
fn values() {
    for (value, ty) in [
        (quote!("draft"), quote!(String)),
        (quote!("draft"), quote!(Option<Status>)),
        (quote!(0), quote!(i64)),
        (quote!(-1), quote!(Option<i32>)),
        (quote!(5_000_000_000_i64), quote!(u64)),
        (quote!(1.5), quote!(f64)),
        (quote!(-1.5), quote!(Decimal)),
        (quote!(1), quote!(BigDecimal)),
        (quote!(true), quote!(bool)),
        (quote!(false), quote!(Option<bool>)),
        (quote!("{}"), quote!(Json)),
    ] {
        becomes(quote!(default = #value), ty, quote!(default_value = #value));
    }
    let whole = "the default of `i64` is a whole number";
    fails(quote!(default = 1.5), quote!(i64), whole);
    fails(quote!(default = 1f64), quote!(i64), whole);
    fails(quote!(default = "1"), quote!(Option<i64>), whole);
    fails(
        quote!(default = 1),
        quote!(bool),
        "the default of `bool` is `true` or `false`",
    );
    fails(
        quote!(default = "0"),
        quote!(f64),
        "the default of `f64` is a number",
    );
    fails(
        quote!(default = true),
        quote!(Decimal),
        "the default of `Decimal` is a number",
    );
    fails(
        quote!(default = 'a'),
        quote!(String),
        "a default is a text, a number",
    );
    fails(
        quote!(default = b"a"),
        quote!(Bytes),
        "a default is a text, a number",
    );
}

/// CL7: SQL in quotes is an error that shows what to write, on every type.
#[test]
fn sql_in_quotes() {
    let begin = "in quotes this is a text and not SQL.";
    for (written, advice) in [
        ("now()", "Remove the quotes: `default = now()`"),
        (
            "current_date",
            "Remove the quotes: `default = current_date`",
        ),
        (
            "CURRENT_TIMESTAMP",
            "Remove the quotes: `default = CURRENT_TIMESTAMP`",
        ),
        ("1 + now()", "Write `default = sql(\"1 + now()\")`"),
    ] {
        for ty in [quote!(String), quote!(i64), quote!(ChronoDateTimeUtc)] {
            let errors = errors_of(&quote!(#[column(default = #written)]), &ty);
            assert_eq!(errors, [format!("{begin} {advice}")]);
        }
    }
}

/// CL8: SQL keeps exactly the text that is written.
#[test]
fn sql() {
    let spaced: TokenStream = "now ( )".parse().unwrap();
    for (written, sql) in [
        (quote!(now()), r#""now()""#),
        (spaced, r#""now()""#),
        (quote!(gen_random_uuid()), r#""gen_random_uuid()""#),
        (quote!(CURRENT_TIMESTAMP), r#""CURRENT_TIMESTAMP""#),
        (quote!(current_date), r#""current_date""#),
        (
            quote!(sql("now() + interval '1 day'")),
            r#""now() + interval '1 day'""#,
        ),
        (quote!(sql(r#"a"b\c"#)), r#""a\"b\\c""#),
        (quote!(sql("(1 + 1)",)), r#""(1 + 1)""#),
    ] {
        let expected = format!("sea_orm::sea_query::Expr::cust({sql})");
        becomes(
            quote!(default = #written),
            quote!(i64),
            quote!(default_expr = #expected),
        );
    }
}

/// CL8: what is neither a value nor SQL, with the text of the user.
#[test]
fn defaults_that_cannot_be_read() {
    let ty = || quote!(Status);
    for (written, name) in [
        (quote!(DEFAULT_PRICE), "DEFAULT_PRICE"),
        (quote!(LOCALTIMESTAMP), "LOCALTIMESTAMP"),
        (quote!(Role::Admin), "Role::Admin"),
        (quote!(Role::first()), "Role::first()"),
        (quote!(Role::nth(1, 2)), "Role::nth(..)"),
        (
            quote!(<Role as Default>::default()),
            "<Role as Default>::default()",
        ),
    ] {
        let message = format!("the database cannot read `{name}` of your program. Write the value");
        fails(quote!(default = #written), ty(), &message);
    }
    let message = "write SQL with arguments as a text: `default = sql(\"nextval(..)\")`";
    fails(quote!(default = nextval("a")), ty(), message);
    for written in [
        quote!(sql()),
        quote!(sql(1)),
        quote!(sql("")),
        quote!(sql("a", "b")),
        quote!(sql),
    ] {
        fails(quote!(default = #written), ty(), "`sql` takes a text");
    }
    for written in [
        quote!(|| 1),
        quote!(1 + 2),
        quote!('a'),
        quote!((now())),
        quote!(-now()),
        quote!(now!()),
    ] {
        fails(
            quote!(default = #written),
            ty(),
            "a default is a text, a number",
        );
    }
    fails(quote!(default), ty(), "a default is a text, a number");
    fails(quote!(default =), ty(), "a default is a text, a number");
}

/// CL9: what `#[sea_orm(..)]` says again is an error, and other settings of it are not.
#[test]
fn settings_of_both_attributes() {
    for (own, other) in [
        (quote!(name = "a"), quote!(column_name = "b")),
        (quote!(type = "text"), quote!(column_type = "Text")),
        (quote!(default = "a"), quote!(default_value = "a")),
        (quote!(default = now()), quote!(default_expr = "a")),
        (quote!(comment = "a"), quote!(comment = "b")),
        (quote!(index), quote!(indexed)),
        (quote!(unique = "a"), quote!(unique_key = "a")),
        (quote!(renamed_from = "a"), quote!(renamed_from = "a")),
    ] {
        for attributes in [
            quote!(#[column(#own)] #[sea_orm(extra = "x", #other)]),
            quote!(#[sea_orm(#other)] #[column(#own)]),
        ] {
            let errors = errors_of(&attributes, &quote!(String));
            assert_eq!(errors.len(), 1, "{attributes}: {errors:?}");
        }
        let conditional = quote!(#[column(#own)] #[cfg_attr(test, sea_orm(#other))]);
        assert_eq!(errors_of(&conditional, &quote!(String)), [""; 0]);
    }
    let different = quote!(#[column(name = "a")] #[sea_orm(indexed, extra = "name")]);
    assert_eq!(errors_of(&different, &quote!(String)), [""; 0]);
}

/// CL10: `index` says nothing on a unique column, and a group does.
#[test]
fn unique_columns() {
    let index = "a unique column has an index already: remove `index`";
    for unique in [quote!(#[unique]), quote!(#[sea_orm(unique)])] {
        let ty = quote!(String);
        assert_eq!(errors_of(&quote!(#unique #[column(index)]), &ty), [index]);
        let group = quote!(#[column(unique = "a", name = "b")] #unique);
        assert_eq!(errors_of(&group, &ty), [""; 0]);
    }
}

/// CC1 to CC3: returns the constants for a field `value` with `attributes`, without what is the same for all.
fn constants(attributes: TokenStream) -> Vec<String> {
    let output = entity(&attributes, &quote!(String));
    let file: syn::File = syn::parse2(output).unwrap();
    let modules = file.items.into_iter().filter_map(|item| match item {
        syn::Item::Mod(module) => module.content,
        _ => None,
    });
    let constants = modules
        .flat_map(|(_, items)| items)
        .filter_map(|item| match item {
            // `_` is the check that a field can be written as JSON.
            syn::Item::Const(constant) if constant.ident != "Id" && constant.ident != "_" => {
                Some(constant)
            }
            _ => None,
        });
    constants.map(|one| text(one.to_token_stream())).collect()
}

/// CC1 and CC2: a column has a constant with the name of its variant, its comment and its conditions.
#[test]
fn columns_have_constants() {
    let allow = quote!(#[allow(non_upper_case_globals, dead_code)]);
    let about = quote!(#[doc = " The column `value`."]);
    let plain = text(quote!(#about #allow pub(super) const Value: Column = Column::Value;));
    for attributes in [
        quote!(),
        quote!(#[column(name = "x")]),
        quote!(#[belongs_to(User)]),
    ] {
        assert_eq!(constants(attributes), [plain.as_str()]);
    }
    let named = text(quote!(#about #allow pub(super) const Other: Column = Column::Other;));
    assert_eq!(
        constants(quote!(#[sea_orm(indexed, enum_name = "Other")])),
        [named]
    );
    assert_eq!(
        constants(quote!(#[cfg(unix)])),
        [format!("#[cfg(unix)]{plain}")]
    );
}

/// CC3: the fields without a constant.
#[test]
fn some_columns_have_no_constant() {
    for attributes in [
        quote!(#[sea_orm(ignore)]),
        quote!(#[sea_orm(enum_name = "Entity")]),
        quote!(#[sea_orm(enum_name = "Model")]),
        quote!(#[sea_orm(enum_name = "Some")]),
        quote!(#[sea_orm(enum_name = "None")]),
        quote!(#[sea_orm(enum_name = "Ok")]),
        quote!(#[sea_orm(enum_name = "Err")]),
        quote!(#[sea_orm(enum_name = "id")]),
        quote!(#[cfg_attr(unix, sea_orm(ignore))]),
        quote!(#[cfg_attr(unix, serde(skip), cfg_attr(test, sea_orm(enum_name = "A")))]),
        quote!(#[cfg_attr(unix, cfg(test))]),
    ] {
        let label = attributes.to_string();
        assert_eq!(constants(attributes), [""; 0], "{label}");
    }
    assert_eq!(
        constants(quote!(#[cfg_attr(unix, sea_orm(indexed))])).len(),
        1
    );
}
