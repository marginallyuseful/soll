mod common;

use std::collections::{BTreeMap, HashMap};

use common::collect_for_test;
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_facts::custom::rust_includes::{RustIncludeCollector, RUST_INCLUDES};
use soll_facts::custom::traits::{AstContext, CollectorContext};

fn includes(source: &str) -> BTreeMap<String, String> {
    annotation(source)
        .into_iter()
        .filter(|(key, _)| !key.starts_with("Call:"))
        .collect()
}

fn calls(source: &str) -> BTreeMap<String, String> {
    annotation(source)
        .into_iter()
        .filter(|(key, _)| key.starts_with("Call:"))
        .collect()
}

fn annotation(source: &str) -> BTreeMap<String, String> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .expect("tree-sitter-rust grammar must load");
    let tree = parser.parse(source, None).expect("tree");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/unit.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let ctx = CollectorContext {
        ast: AstContext::Rust { tree: &tree },
        source,
        path: &path,
        file_id,
        imports: &[],
    };
    let output = collect_for_test(
        &RustIncludeCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    let found: HashMap<String, String> = output.annotations.get(&RUST_INCLUDES).unwrap_or_default();
    found.into_iter().collect()
}

fn entries(list: &[(&str, &str)]) -> BTreeMap<String, String> {
    list.iter()
        .map(|(key, name)| (key.to_string(), name.to_string()))
        .collect()
}

#[test]
fn a_string_literal_is_a_relative_path() {
    assert_eq!(
        includes("include!(\"../shared.rs\");"),
        entries(&[("Relative:../shared.rs", "include")])
    );
}

#[test]
fn the_three_macros_are_recorded_with_their_names() {
    let found = includes(
        "const A: &str = include_str!(\"a.txt\");\nconst B: &[u8] = include_bytes!(\"b.bin\");\n",
    );

    assert_eq!(
        found,
        entries(&[
            ("Relative:a.txt", "include_str"),
            ("Relative:b.bin", "include_bytes")
        ])
    );
}

#[test]
fn a_raw_string_literal_is_a_relative_path() {
    assert_eq!(
        includes("include!(r#\"gen/a.rs\"#);"),
        entries(&[("Relative:gen/a.rs", "include")])
    );
}

#[test]
fn concat_of_literals_joins_the_literals() {
    assert_eq!(
        includes("include!(concat!(\"gen/\", \"a\", \".rs\",));"),
        entries(&[("Relative:gen/a.rs", "include")])
    );
}

#[test]
fn the_manifest_dir_gives_a_path_below_the_package() {
    assert_eq!(
        includes("include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/data/a.rs\"));"),
        entries(&[("Manifest:data/a.rs", "include")])
    );
}

#[test]
fn the_out_dir_gives_the_out_dir_kind() {
    assert_eq!(
        includes("include!(concat!(env!(\"OUT_DIR\"), \"/gen.rs\"));"),
        entries(&[("OutDir:", "include")])
    );
}

#[test]
fn an_out_dir_with_another_unresolved_part_gives_the_out_dir_kind() {
    assert_eq!(
        includes("include!(concat!(env!(\"OUT_DIR\"), env!(\"NAME\")));"),
        entries(&[("OutDir:", "include")])
    );
}

#[test]
fn an_option_env_of_another_name_is_unresolved() {
    let found = includes("include_str!(option_env!(\"EXTRA\").unwrap());");

    assert_eq!(found.len(), 1);
    assert!(found.keys().all(|key| key.starts_with("Unresolved:")));
}

#[test]
fn a_custom_macro_is_unresolved() {
    let found = includes("include_str!(target!());");

    assert_eq!(found.len(), 1);
    assert!(found.keys().all(|key| key.starts_with("Unresolved:")));
}

#[test]
fn another_variable_is_unresolved() {
    let found = includes("include!(env!(\"EXTRA\"));");

    assert_eq!(found.len(), 1);
    assert!(found.keys().all(|key| key.starts_with("Unresolved:")));
}

#[test]
fn an_escape_in_the_literal_is_unresolved() {
    let found = includes("include!(\"a\\\\b.rs\");");

    assert!(found.keys().all(|key| key.starts_with("Unresolved:")));
    assert_eq!(found.len(), 1);
}

#[test]
fn a_manifest_dir_after_a_literal_is_unresolved() {
    let found = includes("include!(concat!(\"x\", env!(\"CARGO_MANIFEST_DIR\")));");

    assert!(found.keys().all(|key| key.starts_with("Unresolved:")));
    assert_eq!(found.len(), 1);
}

#[test]
fn a_scoped_macro_name_in_a_function_body_is_recorded() {
    assert_eq!(
        includes("fn f() -> &'static str {\n    std::include_str!(\"a.txt\")\n}\n"),
        entries(&[("Relative:a.txt", "include_str")])
    );
}

#[test]
fn a_call_in_a_macro_rules_body_is_recorded_with_the_macro_name() {
    assert_eq!(
        annotation("macro_rules! m {\n    () => {\n        include_str!(\"a.txt\")\n    };\n}\n"),
        entries(&[("Macro:m:Relative:a.txt", "include_str")])
    );
}

#[test]
fn a_macro_parameter_in_a_macro_rules_body_is_unresolved_for_the_macro() {
    assert_eq!(
        annotation(
            "macro_rules! m {\n    ($p:literal) => {\n        include_str!($p)\n    };\n}\n"
        ),
        entries(&[("Macro:m:Unresolved:$p", "include_str")])
    );
}

#[test]
fn a_call_of_another_macro_in_a_macro_rules_body_is_recorded_for_the_macro() {
    assert_eq!(
        annotation("macro_rules! m {\n    () => {\n        other!()\n    };\n}\n"),
        entries(&[("Macro:m:Call:other", "other")])
    );
}

#[test]
fn a_recursive_call_in_a_macro_rules_body_is_not_recorded() {
    assert!(annotation("macro_rules! m {\n    () => {\n        m!()\n    };\n}\n").is_empty());
}

#[test]
fn a_macro_with_another_name_is_recorded_as_a_call() {
    let source = "fn f() { println!(\"a.txt\"); my_include!(\"b\"); }";
    assert!(includes(source).is_empty());
    assert_eq!(
        calls(source),
        entries(&[
            ("Call:my_include", "my_include"),
            ("Call:println", "println")
        ])
    );
}

#[test]
fn a_scoped_macro_call_is_recorded_with_its_last_segment() {
    assert_eq!(
        calls("fn f() -> &'static str { crate::text!() }"),
        entries(&[("Call:text", "text")])
    );
}

#[test]
fn an_include_in_a_call_argument_of_another_macro_is_recorded() {
    assert_eq!(
        includes("fn f() { assert_eq!(include_str!(\"a.txt\"), \"x\"); }"),
        entries(&[("Relative:a.txt", "include_str")])
    );
}

#[test]
fn a_call_of_a_renamed_include_macro_is_recorded_with_the_original_name() {
    assert_eq!(
        includes("use std::include_str as embed;\nconst T: &str = embed!(\"a.txt\");\n"),
        entries(&[("Relative:a.txt", "include_str")])
    );
}

#[test]
fn a_renamed_include_macro_in_a_use_group_is_recorded() {
    assert_eq!(
        includes(
            "use core::{include as inc, include_bytes as raw};\ninc!(\"a.rs\");\nconst B: &[u8] = raw!(\"b.bin\");\n"
        ),
        entries(&[
            ("Relative:a.rs", "include"),
            ("Relative:b.bin", "include_bytes")
        ])
    );
}

#[test]
fn a_macro_with_the_name_of_an_alias_without_the_use_is_a_call() {
    let source = "macro_rules! embed {\n    ($x:literal) => {\n        $x\n    };\n}\nconst T: &str = embed!(\"a.txt\");\n";
    assert!(includes(source).is_empty());
    assert_eq!(calls(source), entries(&[("Call:embed", "embed")]));
}

#[test]
fn a_rename_of_another_macro_is_not_an_include() {
    let source =
        "use std::println as include_str_like;\nfn f() { include_str_like!(\"a.txt\"); }\n";
    assert!(includes(source).is_empty());
}

#[test]
fn an_include_in_a_macro_defined_in_a_macro_call_is_also_an_include_of_the_file() {
    let found = includes(
        "wrap! {\n    macro_rules! m {\n        () => { include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/data.txt\")) };\n    }\n}\n",
    );
    assert_eq!(
        found.get("Macro:m:Manifest:data.txt").map(String::as_str),
        Some("include_str")
    );
    assert_eq!(
        found.get("Manifest:data.txt").map(String::as_str),
        Some("include_str")
    );
}

#[test]
fn a_call_of_an_include_alias_is_also_a_call_of_the_macro_with_that_name() {
    let source = "mod m {\n    use std::include_str as load;\n    const A: &str = load!(\"x.txt\");\n}\nmod n {\n    use crate::load;\n    const B: (&str, &str) = load!(\"k\");\n}\n";
    assert_eq!(
        includes(source),
        entries(&[
            ("Relative:k", "include_str"),
            ("Relative:x.txt", "include_str")
        ])
    );
    assert_eq!(calls(source), entries(&[("Call:load", "load")]));
}

#[test]
fn a_call_of_an_include_alias_in_a_macro_body_is_also_a_call_of_that_name() {
    let source = "use std::include_str as load;\nmacro_rules! outer {\n    () => {\n        load!(\"x.txt\")\n    };\n}\n";
    let found = includes(source);
    assert_eq!(
        found.get("Macro:outer:Relative:x.txt").map(String::as_str),
        Some("include_str")
    );
    assert_eq!(
        found.get("Macro:outer:Call:load").map(String::as_str),
        Some("load")
    );
}

#[test]
fn a_path_attribute_in_macro_tokens_is_hidden() {
    let call = includes("cfg_if::cfg_if! { if #[cfg(test)] { #[path = \"x.rs\"] mod s; } }");
    assert_eq!(call.get("Hidden:path").map(String::as_str), Some("path"));
    let body = includes("macro_rules! m { ($p:literal) => { #[path = $p] mod s; } }");
    assert_eq!(body.get("Hidden:path").map(String::as_str), Some("path"));
    assert!(includes("#[path = \"x.rs\"]\nmod s;").is_empty());
    assert!(includes("#[cfg_attr(test, path = \"x.rs\")]\nmod s;").is_empty());
    let both = includes("macro_rules! m { ($p:literal) => { #[cfg(test)] #[path = $p] mod s; } }\nm!(\"../../shared/s.rs\");\n");
    assert!(both.contains_key("Hidden:path"), "{both:?}");
}

#[test]
fn an_attribute_built_from_fragments_or_with_a_comment_is_hidden() {
    let name = includes("macro_rules! m { ($a:ident, $p:literal) => { #[$a = $p] mod s; } }");
    assert!(name.contains_key("Hidden:path"), "{name:?}");
    let comment = includes("macro_rules! m { ($p:literal) => { #[path /* c */ = $p] mod s; } }");
    assert!(comment.contains_key("Hidden:path"), "{comment:?}");
    let line = includes("m! { #[path // c\n = \"x.rs\"] mod s; }");
    assert!(line.contains_key("Hidden:path"), "{line:?}");
}

#[test]
fn a_forwarded_attribute_or_an_assignment_is_not_hidden() {
    let forward = "macro_rules! m { ($(#[$meta:meta])* $n:ident) => { $(#[$meta])* mod $n {} } }";
    assert!(includes(forward).is_empty());
    let assign = "macro_rules! m { ($x:ident) => { let mut $x = 1; $x = 2; } }";
    assert!(includes(assign).is_empty());
    let nested = "macro_rules! m { ($a:ident) => { #[cfg_attr(test, $a)] mod s; } }";
    assert!(includes(nested).is_empty());
}

#[test]
fn an_inline_module_with_a_path_is_hidden_when_a_walk_cannot_follow_it() {
    let cfg_attr = includes("#[cfg_attr(all(), path = \"../x\")]\nmod x { mod s; }");
    assert!(cfg_attr.contains_key("Hidden:path"), "{cfg_attr:?}");
    let call = includes("#[path = \"../x\"]\nmod x { w! { mod s; } }");
    assert!(call.contains_key("Hidden:path"), "{call:?}");
    let nested = includes("#[path = \"../x\"]\nmod x { mod y { w! { mod s; } } }");
    assert!(nested.contains_key("Hidden:path"), "{nested:?}");
    assert!(includes("#[path = \"../x\"]\nmod x { mod s; }").is_empty());
    assert!(includes("mod x { w! { mod s; } }").is_empty());
    assert!(includes("#[path = \"x.rs\"]\nmod s;").is_empty());
    assert!(includes("#[doc = \"the path\"]\nmod x { w! { mod s; } }").is_empty());
}
