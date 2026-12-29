//! A raw name (`r#name`) gives the same facts as the plain name.
//!
//! Each row is a pair of sources. The facts of the raw form must equal the facts of the plain
//! form, so that a raw name does not hide a path, a test or a macro from the selection.

mod common;

use std::collections::{BTreeMap, HashMap};

use common::collect_for_test;
use soll_core::{AnnotationKey, DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_facts::custom::rust_cfg::{RustCfgCollector, RUST_CFG};
use soll_facts::custom::rust_includes::rust_includes_of_source;
use soll_facts::custom::rust_macro_use::RustMacroUseCollector;
use soll_facts::custom::rust_path_refs::{RustPathRefCollector, RUST_PATH_REFS, RUST_TREE_ITEMS};
use soll_facts::custom::rust_test::{RustTestDetector, RUST_TEST_FN_COUNT};
use soll_facts::custom::traits::{AstContext, CollectorContext, FactCollector};
use soll_parser::traits::LanguageParser;
use soll_parser::RustParser;

type Map = BTreeMap<String, String>;

fn run(collector: &dyn FactCollector, source: &str) -> soll_core::annotations::Annotations {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .expect("grammar");
    let tree = parser.parse(source, None).expect("tree");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = RustParser::new().parse(source, &path, file_id, &mut interner, &mut diagnostics);
    let ctx = CollectorContext {
        ast: AstContext::Rust { tree: &tree },
        source,
        path: &path,
        file_id,
        imports: &parsed.imports,
    };
    collect_for_test(collector, &ctx, &mut interner, &mut diagnostics).annotations
}

fn map(
    collector: &dyn FactCollector,
    source: &str,
    key: &AnnotationKey<HashMap<String, String>>,
) -> Map {
    run(collector, source)
        .get(key)
        .unwrap_or_default()
        .into_iter()
        .collect()
}

fn parser_cfg(source: &str) -> Map {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = RustParser::new().parse(source, &path, file_id, &mut interner, &mut diagnostics);
    parsed
        .annotations
        .get(&RUST_CFG)
        .unwrap_or_default()
        .into_iter()
        .collect()
}

thread_local! {
    static FAILURES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn same<T: PartialEq + std::fmt::Debug>(label: &str, plain: T, raw: T, nonempty: bool, empty: &T) {
    let failure = |text: String| FAILURES.with(|all| all.borrow_mut().push(text));
    if plain != raw {
        failure(format!("{label}: plain {plain:?}, raw {raw:?}"));
    } else if nonempty && &plain == empty {
        failure(format!("{label}: the plain form has no facts"));
    }
}

fn finish() {
    let failures = FAILURES.with(|all| all.take());
    assert!(
        failures.is_empty(),
        "{} rows differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn a_raw_include_macro_gives_the_facts_of_the_plain_name() {
    let rows = [
        ("include_str!(\"a.txt\");", "r#include_str!(\"a.txt\");"),
        ("include!(\"a.rs\");", "std::r#include!(\"a.rs\");"),
        (
            "use std::include_str as inc;\nconst A: &str = inc!(\"a.txt\");",
            "use std::r#include_str as inc;\nconst A: &str = inc!(\"a.txt\");",
        ),
        (
            "use std::include_str as inc;\nconst A: &str = inc!(\"a.txt\");",
            "use std::include_str as r#inc;\nconst A: &str = inc!(\"a.txt\");",
        ),
        (
            "macro_rules! m { () => { include_str!(\"a.txt\") } }\nm!();",
            "macro_rules! m { () => { r#include_str!(\"a.txt\") } }\nm!();",
        ),
        (
            "const A: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/a.txt\"));",
            "const A: &str = include_str!(r#concat!(r#env!(\"CARGO_MANIFEST_DIR\"), \"/a.txt\"));",
        ),
    ];
    for (plain, raw) in rows {
        let facts = |source: &str| rust_includes_of_source(source).into_iter().collect::<Map>();
        let (plain_facts, raw_facts) = (facts(plain), facts(raw));
        let keys = |facts: &Map| facts.keys().cloned().collect::<Vec<_>>();
        // A raw `concat` or `env` may widen to `Unresolved`. It must not name fewer files.
        if raw.contains("r#concat") {
            assert!(
                keys(&raw_facts)
                    .iter()
                    .any(|key| key.starts_with("Unresolved:") || key.starts_with("Manifest:")),
                "{raw}: {raw_facts:?}"
            );
            continue;
        }
        same(raw, plain_facts, raw_facts, true, &Map::new());
    }
    finish();
}

#[test]
fn a_raw_attribute_name_gives_the_facts_of_the_plain_name() {
    let macro_use = |source: &str| map(&RustMacroUseCollector::new(), source, &MACRO_KIND);
    same(
        "macro_use",
        macro_use("#[macro_use]\nmod m;\n"),
        macro_use("#[r#macro_use]\nmod m;\n"),
        true,
        &Map::new(),
    );
    let cfg = |source: &str| map(&RustCfgCollector::new(), source, &RUST_CFG);
    for raw in ["#[r#cfg(test)]", "#[cfg(r#test)]"] {
        let source = format!("{raw}\nmod t {{ use std::collections::HashMap; }}\n");
        same(
            raw,
            cfg("#[cfg(test)]\nmod t { use std::collections::HashMap; }\n"),
            cfg(&source),
            true,
            &Map::new(),
        );
    }
    let parsed = |condition: &str| parser_cfg(&format!("#[{condition}]\nmod s;\n"));
    same(
        "parser cfg",
        parsed("cfg(feature = \"x\")"),
        parsed("r#cfg(feature = \"x\")"),
        true,
        &Map::new(),
    );
    let tests = |attribute: &str| {
        run(
            &RustTestDetector::new(),
            &format!("{attribute}\nfn t() {{}}\n"),
        )
        .get(&RUST_TEST_FN_COUNT)
        .unwrap_or(0)
    };
    for raw in [
        "#[r#test]",
        "#[cfg_attr(all(), r#test)]",
        "#[r#cfg_attr(all(), test)]",
        "#[r#cfg_attr(all(), r#test)]",
    ] {
        same(raw, tests("#[test]"), tests(raw), true, &0);
    }
    finish();
}

#[test]
fn a_raw_name_in_a_path_reference_gives_the_facts_of_the_plain_name() {
    let refs = |source: &str| {
        let collector = RustPathRefCollector::new();
        let mut all = map(&collector, source, &RUST_PATH_REFS);
        all.extend(map(&collector, source, &RUST_TREE_ITEMS));
        all
    };
    let rows = [
        (
            "#[cfg_attr(all(), my_attr)]\nfn f() {}\n",
            "#[r#cfg_attr(all(), my_attr)]\nfn f() {}\n",
        ),
        (
            "#[cfg_attr(all(), cfg_attr(all(), my_attr))]\nfn f() {}\n",
            "#[cfg_attr(all(), r#cfg_attr(all(), my_attr))]\nfn f() {}\n",
        ),
        (
            "#[derive(Debug)]\nstruct A;\n",
            "#[r#derive(Debug)]\nstruct A;\n",
        ),
        (
            "fn f() { std::mem::drop(1); }\n",
            "fn f() { r#std::mem::drop(1); }\n",
        ),
        (
            "fn f() { let _ = concat!(\"a\", \"b\"); }\n",
            "fn f() { let _ = r#concat!(\"a\", \"b\"); }\n",
        ),
    ];
    for (plain, raw) in rows {
        // Built-in attributes and std paths have no facts, which the raw form must keep.
        let nonempty =
            !plain.contains("derive") && !plain.contains("std::") && !plain.contains("concat");
        same(raw, refs(plain), refs(raw), nonempty, &Map::new());
    }
    finish();
}

const MACRO_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", soll_core::TypeTag::HashMapStringString);
