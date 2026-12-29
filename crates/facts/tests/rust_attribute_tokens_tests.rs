//! Spaces, newlines and comments between the tokens of an attribute or a path do not change the facts.
//!
//! Each form is a list of tokens. The test joins the tokens with each kind of separator, at all
//! boundaries and in a mix, and compares the facts with the facts of the plain form.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_facts::custom::rust_includes::rust_includes_of_source;
use soll_parser::traits::LanguageParser;
use soll_parser::RustParser;

const RUST_PATH_OVERRIDE: AnnotationKey<HashMap<String, Vec<String>>> =
    AnnotationKey::new("rust.path_override", TypeTag::HashMapStringVecString);

const SEPARATORS: [&str; 6] = [" ", "   \t  ", "\n", "/* c */", " // c\n", "\n/* a\nb */\n"];

type Facts = (
    BTreeMap<String, String>,
    BTreeMap<String, Vec<String>>,
    BTreeSet<String>,
);

fn facts(source: &str) -> Facts {
    let includes = rust_includes_of_source(source).into_iter().collect();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = RustParser::new().parse(source, &path, file_id, &mut interner, &mut diagnostics);
    let overrides: HashMap<String, Vec<String>> = parsed
        .annotations
        .get(&RUST_PATH_OVERRIDE)
        .unwrap_or_default();
    let imports = parsed
        .imports
        .iter()
        .map(|import| import.specifier.resolve(&interner).to_string())
        .collect();
    (includes, overrides.into_iter().collect(), imports)
}

fn join(tokens: &[&str], separator: impl Fn(usize) -> &'static str) -> String {
    let mut text = String::new();
    for (index, token) in tokens.iter().enumerate() {
        if index > 0 {
            text += separator(index - 1);
        }
        text += token;
    }
    text
}

/// The variants of a form: one separator at every boundary, and two rotating mixes.
fn variants(tokens: &[&str]) -> Vec<String> {
    let mut all: Vec<String> = SEPARATORS
        .iter()
        .map(|separator| join(tokens, |_| separator))
        .collect();
    all.push(join(tokens, |at| SEPARATORS[at % SEPARATORS.len()]));
    all.push(join(tokens, |at| SEPARATORS[(at + 3) % SEPARATORS.len()]));
    all
}

/// Checks the plain form with `check`, then compares each variant with it.
fn assert_same(label: &str, prefix: &str, tokens: &[&str], suffix: &str, check: impl Fn(&Facts)) {
    let plain_spaced = facts(&format!("{prefix}{}{suffix}", tokens.join(" ")));
    check(&plain_spaced);
    for variant in variants(tokens) {
        let source = format!("{prefix}{variant}{suffix}");
        assert_eq!(facts(&source), plain_spaced, "{label}: {source}");
    }
}

fn hidden(found: &Facts) -> bool {
    found.0.contains_key("Hidden:path")
}

fn overrides(found: &Facts, name: &str) -> Vec<String> {
    found.1.get(name).cloned().unwrap_or_default()
}

#[test]
fn a_path_attribute_on_an_inline_module_with_a_macro_call() {
    let tail = [
        " ", "mod", " ", "x", " ", "{", " ", "f", "!", "(", ")", ";", " ", "}",
    ];
    let forms: [(&str, Vec<&str>); 5] = [
        ("path", vec!["#", "[", "path", "=", "\"../s\"", "]"]),
        ("raw name", vec!["#", "[", "r#path", "=", "\"../s\"", "]"]),
        (
            "cfg_attr",
            vec![
                "#", "[", "cfg_attr", "(", "all", "(", ")", ",", "path", "=", "\"../s\"", ")", "]",
            ],
        ),
        (
            "nested cfg_attr",
            vec![
                "#", "[", "cfg_attr", "(", "all", "(", ")", ",", "cfg_attr", "(", "all", "(", ")",
                ",", "path", "=", "\"../s\"", ")", ")", "]",
            ],
        ),
        (
            "cfg_attr with other entries",
            vec![
                "#",
                "[",
                "cfg_attr",
                "(",
                "all",
                "(",
                ")",
                ",",
                "allow",
                "(",
                "dead_code",
                ")",
                ",",
                "path",
                "=",
                "\"../s\"",
                ")",
                "]",
            ],
        ),
    ];
    for (label, mut tokens) in forms {
        tokens.extend(tail.iter().filter(|t| **t != " "));
        assert_same(label, "", &tokens, "\n", |found| {
            assert!(hidden(found), "{label}: plain form is hidden: {found:?}");
        });
    }
}

#[test]
fn an_attribute_without_a_path_is_not_hidden() {
    let tokens = [
        "#",
        "[",
        "cfg_attr",
        "(",
        "all",
        "(",
        ")",
        ",",
        "allow",
        "(",
        "dead_code",
        ")",
        ")",
        "]",
        "mod",
        "x",
        "{",
        "f",
        "!",
        "(",
        ")",
        ";",
        "}",
    ];
    assert_same("no path", "", &tokens, "\n", |found| {
        assert!(!hidden(found), "{found:?}");
    });
}

#[test]
fn a_path_attribute_on_an_outline_module() {
    let forms: [(&str, Vec<&str>); 4] = [
        (
            "path",
            vec!["#", "[", "path", "=", "\"../s.rs\"", "]", "mod", "s", ";"],
        ),
        (
            "cfg_attr",
            vec![
                "#",
                "[",
                "cfg_attr",
                "(",
                "all",
                "(",
                ")",
                ",",
                "path",
                "=",
                "\"../s.rs\"",
                ")",
                "]",
                "mod",
                "s",
                ";",
            ],
        ),
        (
            "nested cfg_attr",
            vec![
                "#",
                "[",
                "cfg_attr",
                "(",
                "all",
                "(",
                ")",
                ",",
                "cfg_attr",
                "(",
                "all",
                "(",
                ")",
                ",",
                "path",
                "=",
                "\"../s.rs\"",
                ")",
                ")",
                "]",
                "mod",
                "s",
                ";",
            ],
        ),
        (
            "cfg_attr raw string",
            vec![
                "#",
                "[",
                "cfg_attr",
                "(",
                "all",
                "(",
                ")",
                ",",
                "path",
                "=",
                "r#\"../s.rs\"#",
                ")",
                "]",
                "mod",
                "s",
                ";",
            ],
        ),
    ];
    for (label, tokens) in forms {
        assert_same(label, "", &tokens, "\n", |found| {
            assert!(
                overrides(found, "s").contains(&"../s.rs".to_string()),
                "{label}: {found:?}"
            );
        });
    }
}

#[test]
fn a_path_in_the_tokens_of_a_macro_is_hidden() {
    let forms: [(&str, Vec<&str>); 4] = [
        ("literal parameter", vec!["#", "[", "path", "=", "$p", "]"]),
        ("fragment name", vec!["#", "[", "$a", "=", "$p", "]"]),
        ("raw name", vec!["#", "[", "r#path", "=", "$p", "]"]),
        ("assignment", vec!["path", "=", "$p", ";"]),
    ];
    for (label, tokens) in forms {
        let prefix = "macro_rules! m { ($a:ident, $p:literal) => { ";
        assert_same(label, prefix, &tokens, " mod s; } }\n", |found| {
            assert!(hidden(found), "{label}: {found:?}");
        });
    }
}

#[test]
fn an_include_alias_and_a_path_of_an_include_macro() {
    let aliased = ["use", "std", "::", "include_str", "as", "i", ";"];
    assert_same(
        "use alias",
        "",
        &aliased,
        "\nfn f() { i!(\"x.rs\"); }\n",
        |found| {
            assert!(found.0.contains_key("Relative:x.rs"), "{found:?}");
        },
    );
    let scoped = ["std", "::", "include_str", "!", "(", "\"x.rs\"", ")", ";"];
    assert_same("scoped call", "fn f() { ", &scoped, " }\n", |found| {
        assert!(found.0.contains_key("Relative:x.rs"), "{found:?}");
    });
}

#[test]
fn an_include_argument_with_a_comment() {
    let out_dir = [
        "include",
        "!",
        "(",
        "concat",
        "!",
        "(",
        "env",
        "!",
        "(",
        "\"OUT_DIR\"",
        ")",
        ",",
        "\"/x.rs\"",
        ")",
        ")",
        ";",
    ];
    assert_same("out dir", "", &out_dir, "\n", |found| {
        assert!(
            found.0.keys().any(|key| key.starts_with("OutDir")),
            "{found:?}"
        );
    });
    let literal = ["include", "!", "(", "\"../x.rs\"", ")", ";"];
    assert_same("literal", "", &literal, "\n", |found| {
        assert!(found.0.contains_key("Relative:../x.rs"), "{found:?}");
    });
    // The text "OUT_DIR" inside a comment does not make the argument an OUT_DIR include.
    let found = facts("include!(\"../x.rs\" /* \"OUT_DIR\" */);\n");
    assert!(found.0.contains_key("Relative:../x.rs"), "{found:?}");
}
