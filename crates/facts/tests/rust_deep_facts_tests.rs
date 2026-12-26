use std::path::Path;

use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;

const WORKER_STACK_BYTES: usize = 2 * 1024 * 1024;
const SHALLOW_CALLS: usize = 20;
const DEEP_CALLS: usize = 300;
const OVERSIZED_KEY: &str = "rust.oversized";

#[derive(Debug, PartialEq)]
struct Facts {
    imports: Vec<String>,
    exports: Vec<String>,
    parsed_annotations: Vec<(String, Vec<u8>)>,
    annotations: Vec<(String, Vec<u8>)>,
    diagnostics: Vec<String>,
    oversized: bool,
}

fn entries(annotations: &soll_core::Annotations) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = annotations
        .raw_entries()
        .iter()
        .filter(|entry| entry.key != OVERSIZED_KEY)
        .map(|entry| (entry.key.clone(), entry.value.clone()))
        .collect();
    out.sort();
    out
}

fn extract(content: String) -> Facts {
    std::thread::Builder::new()
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || {
            let mut fs = MemoryFs::new();
            fs.add_file("/project/src/router.rs", &content);
            let mut interner = Interner::new();
            let mut diagnostics = DiagnosticBag::new();
            let file_id = FileId::new(interner.intern("src/router.rs"));
            let fact = extract_file_fact(
                Path::new("/project/src/router.rs"),
                Path::new("/project"),
                file_id,
                &mut interner,
                &fs,
                &mut diagnostics,
                &FactCollectorRegistry::new().with_defaults(),
            )
            .expect("a fact");
            Facts {
                imports: fact
                    .parsed
                    .imports
                    .iter()
                    .map(|import| {
                        format!(
                            "{} ns={:?} side_effect={} span={:?}",
                            import.specifier.resolve(&interner),
                            import.namespace.map(|n| n.resolve(&interner).to_owned()),
                            import.is_side_effect,
                            import.span
                        )
                    })
                    .collect(),
                exports: fact
                    .parsed
                    .exports
                    .iter()
                    .map(|export| {
                        let names: Vec<&str> = export
                            .names
                            .iter()
                            .map(|n| n.exported.resolve(&interner))
                            .collect();
                        format!("{:?} {names:?} span={:?}", export.kind, export.span)
                    })
                    .collect(),
                parsed_annotations: entries(&fact.parsed.annotations),
                annotations: entries(&fact.annotations),
                diagnostics: diagnostics
                    .diagnostics()
                    .iter()
                    .filter(|d| d.code != ErrorCode::OversizedFile)
                    .map(|d| format!("{:?} {} {:?}", d.code, d.message, d.span))
                    .collect(),
                oversized: fact
                    .annotations
                    .raw_entries()
                    .iter()
                    .any(|entry| entry.key == OVERSIZED_KEY),
            }
        })
        .expect("a worker thread")
        .join()
        .expect("the worker thread does not overflow its stack")
}

fn with_calls(head: &str, calls: usize) -> String {
    format!("{head}\nfn walk(b: B) {{ b{}; }}\n", ".a()".repeat(calls))
}

fn assert_deep_equals_shallow(head: &str) -> Facts {
    let shallow = extract(with_calls(head, SHALLOW_CALLS));
    let deep = extract(with_calls(head, DEEP_CALLS));
    assert!(!shallow.oversized, "the shallow file is parsed");
    assert!(deep.oversized, "the deep file gets the test fallback");
    assert_eq!(
        Facts {
            oversized: false,
            ..deep
        },
        Facts {
            oversized: false,
            ..shallow
        }
    );
    extract(with_calls(head, SHALLOW_CALLS))
}

fn has_key(facts: &Facts, key: &str) -> bool {
    facts.annotations.iter().any(|(k, _)| k == key)
}

#[test]
fn a_deep_file_keeps_its_use_imports() {
    let facts = assert_deep_equals_shallow(
        "use crate::dep;\nuse std::collections::{HashMap, hash_map::Entry};\nuse super::sib as other;\nuse self::x::*;\n",
    );
    assert!(facts.imports.len() >= 5, "{:?}", facts.imports);
    assert!(has_key(&facts, "rust.kind"));
}

#[test]
fn a_deep_file_keeps_its_mod_imports_and_exports() {
    let facts = assert_deep_equals_shallow("mod child;\npub mod open;\n#[cfg(test)]\nmod tests;\n");
    assert_eq!(facts.imports.len(), 3, "{:?}", facts.imports);
    assert_eq!(facts.exports.len(), 1, "{:?}", facts.exports);
}

#[test]
fn a_deep_file_keeps_its_extern_crate_imports() {
    let facts = assert_deep_equals_shallow("extern crate alloc;\nextern crate core as kore;\n");
    assert_eq!(facts.imports.len(), 2, "{:?}", facts.imports);
}

#[test]
fn a_deep_file_keeps_its_pub_use_exports() {
    let facts = assert_deep_equals_shallow(
        "pub use crate::dep::helper;\npub(crate) use crate::dep::more;\n",
    );
    assert_eq!(facts.exports.len(), 2, "{:?}", facts.exports);
    assert!(has_key(&facts, "rust.visibility"));
}

#[test]
fn a_deep_file_keeps_its_path_overrides() {
    let facts = assert_deep_equals_shallow("#[path = \"custom/body.rs\"]\nmod body;\n");
    assert!(has_key(&facts, "rust.path_override"));
}

#[test]
fn a_deep_file_keeps_its_cfg_conditions() {
    let facts = assert_deep_equals_shallow(
        "#[cfg(feature = \"x\")]\nuse crate::gated;\n#[cfg(test)]\nmod checks {\n    use crate::dep::{self, helper};\n}\n",
    );
    assert!(has_key(&facts, "rust.cfg"));
}

#[test]
fn a_deep_file_keeps_its_nested_visibility() {
    let facts = assert_deep_equals_shallow(
        "mod outer {\n    pub use crate::dep::helper;\n    pub(crate) mod inner {\n        pub mod deepest {}\n    }\n}\n",
    );
    assert!(has_key(&facts, "rust.nested_visibility"));
}

#[test]
fn a_deep_file_keeps_its_macro_use_edges() {
    let facts =
        assert_deep_equals_shallow("#[macro_use]\nmod macros;\n#[macro_use]\nextern crate lazy;\n");
    assert!(has_key(&facts, "rust.kind"));
    assert!(facts.imports.len() >= 2, "{:?}", facts.imports);
}

#[test]
fn a_deep_file_keeps_its_include_call_without_a_diagnostic() {
    let facts = assert_deep_equals_shallow("include!(\"generated.rs\");\n");
    assert!(facts.diagnostics.is_empty(), "{:?}", facts.diagnostics);
    assert!(has_key(&facts, "rust.item_macro_calls"));
}

#[test]
fn a_deep_file_keeps_its_test_module_and_test_function_counts() {
    let facts = assert_deep_equals_shallow(
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {}\n}\n#[tokio::test]\nasync fn b() {}\n",
    );
    assert!(has_key(&facts, "rust.has_test_module"));
    assert!(has_key(&facts, "rust.test_fn_count"));
}

#[test]
fn a_deep_file_keeps_its_test_macro_definitions_and_item_macro_calls() {
    let facts = assert_deep_equals_shallow(
        "macro_rules! gen {\n    ($n:ident) => {\n        #[test]\n        fn $n() {}\n    };\n}\ngen!(one);\nproptest! {\n    #[test]\n    fn p() {}\n}\n",
    );
    assert!(has_key(&facts, "rust.test_macro_defs"));
    assert!(has_key(&facts, "rust.item_macro_calls"));
    assert!(has_key(&facts, "rust.macro_test_count"));
}
