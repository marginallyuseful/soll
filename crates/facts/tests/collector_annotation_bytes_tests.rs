mod common;

use common::collect_for_test;
use soll_core::annotations::Annotation;
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_facts::custom::rust_cfg::RustCfgCollector;
use soll_facts::custom::rust_macro_use::RustMacroUseCollector;
use soll_facts::custom::rust_path_refs::RustPathRefCollector;
use soll_facts::custom::rust_visibility::RustVisibilityCollector;
use soll_facts::custom::traits::{AstContext, CollectorContext, FactCollector};

const COUNT: usize = 24;

fn annotation_bytes(collector: &dyn FactCollector, source: &str) -> Vec<(String, Vec<u8>)> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .expect("grammar");
    let tree = parser.parse(source, None).expect("tree");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let ctx = CollectorContext {
        ast: AstContext::Rust { tree: &tree },
        source,
        path: &path,
        file_id,
        imports: &[],
    };
    let output = collect_for_test(collector, &ctx, &mut interner, &mut diagnostics);
    output
        .annotations
        .raw_entries()
        .iter()
        .map(|Annotation { key, value }| (key.clone(), value.clone()))
        .collect()
}

fn assert_equal_bytes(collector: &dyn FactCollector, source: &str) {
    let first = annotation_bytes(collector, source);
    let second = annotation_bytes(collector, source);
    assert!(!first.is_empty(), "the collector wrote no annotation");
    assert!(first == second, "the annotation bytes differ");
}

#[test]
fn the_macro_use_annotation_bytes_are_equal_for_two_runs() {
    let source: String = (0..COUNT)
        .map(|i| format!("#[macro_use]\nmod m{i:02};\n"))
        .collect();

    assert_equal_bytes(&RustMacroUseCollector::new(), &source);
}

#[test]
fn the_nested_visibility_annotation_bytes_are_equal_for_two_runs() {
    let items: String = (0..COUNT)
        .map(|i| format!("    pub(crate) mod n{i:02};\n"))
        .collect();
    let source = format!("mod outer {{\n{items}}}\n");

    assert_equal_bytes(&RustVisibilityCollector::new(), &source);
}

#[test]
fn the_cfg_annotation_bytes_are_equal_for_two_runs() {
    let uses: String = (0..COUNT)
        .map(|i| format!("    use crate::m{i:02}::Item{i:02};\n"))
        .collect();
    let source = format!("#[cfg(test)]\nmod tests {{\n{uses}}}\n");

    assert_equal_bytes(&RustCfgCollector::new(), &source);
}

#[test]
fn the_path_refs_annotation_bytes_are_equal_for_two_runs() {
    let calls: String = (0..COUNT)
        .map(|i| format!("    crate::m{i:02}::f{i:02}();\n"))
        .collect();
    let source = format!("fn t() {{\n{calls}}}\n");

    assert_equal_bytes(&RustPathRefCollector::new(), &source);
}
