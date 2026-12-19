use std::collections::HashSet;
use std::path::Path;

use soll_core::{FileId, MemoryFs, WorkspaceTopology};
use soll_graph::affected::{AffectedSet, SelectionTask};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;

fn build(files: &[(&str, &str)]) -> GraphBuildResult {
    let mut fs = MemoryFs::new();
    for (path, content) in files {
        fs.add_file(&format!("/p/{path}"), content);
    }
    let file_paths: Vec<std::path::PathBuf> = files
        .iter()
        .filter(|(p, _)| p.ends_with(".ts"))
        .map(|(p, _)| std::path::PathBuf::from(format!("/p/{p}")))
        .collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &file_paths,
        root: Path::new("/p"),
        topology: &topology,
        vfs: &fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    result
}

fn id_of(result: &GraphBuildResult, suffix: &str) -> FileId {
    result
        .graph
        .nodes()
        .find(|n| n.path.as_str().ends_with(suffix))
        .unwrap_or_else(|| panic!("{suffix} must be a node"))
        .file_id
}

fn selected(result: &GraphBuildResult, changed: &str) -> HashSet<String> {
    let changed_id = id_of(result, changed);
    let affected = AffectedSet::compute_for_task(&[changed_id], &result.graph, SelectionTask::Test);
    result
        .graph
        .nodes()
        .filter(|n| affected.is_affected(n.file_id))
        .map(|n| n.path.as_str().to_string())
        .collect()
}

const TEST: &str = "import { a } from './a'; a;";
const SIDE_EFFECT_TEST: &str = "import './a';";

#[test]
fn type_only_selection_import_type_leaves_test_closure() {
    let r = build(&[
        ("src/b.ts", "export type T = number;"),
        (
            "src/a.ts",
            "import type { T } from './b'; export const a: T = 1;",
        ),
        ("src/a.test.ts", TEST),
    ]);
    let got = selected(&r, "src/b.ts");
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
    assert!(!got.contains("src/a.ts"), "selected: {got:?}");
    assert!(got.contains("src/b.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_export_type_leaves_test_closure() {
    let r = build(&[
        ("src/b.ts", "export type T = number;"),
        (
            "src/a.ts",
            "export type { T } from './b'; export const a = 1;",
        ),
        ("src/a.test.ts", SIDE_EFFECT_TEST),
    ]);
    let got = selected(&r, "src/b.ts");
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_export_type_star_leaves_test_closure() {
    let r = build(&[
        ("src/b.ts", "export type T = number;"),
        ("src/a.ts", "export type * from './b'; export const a = 1;"),
        ("src/a.test.ts", SIDE_EFFECT_TEST),
    ]);
    let got = selected(&r, "src/b.ts");
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_all_inline_type_specifiers_leave_test_closure() {
    let r = build(&[
        (
            "src/b.ts",
            "export type T = number; export type U = string;",
        ),
        (
            "src/a.ts",
            "import { type T, type U } from './b'; export const a: T | U = 1;",
        ),
        ("src/a.test.ts", TEST),
    ]);
    let got = selected(&r, "src/b.ts");
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_inline_export_specifiers_leave_test_closure() {
    let r = build(&[
        ("src/b.ts", "export type T = number;"),
        (
            "src/a.ts",
            "export { type T } from './b'; export const a = 1;",
        ),
        ("src/a.test.ts", SIDE_EFFECT_TEST),
    ]);
    let got = selected(&r, "src/b.ts");
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_value_and_type_specifier_stays_runtime() {
    let r = build(&[
        ("src/b.ts", "export type T = number; export const v = 1;"),
        (
            "src/a.ts",
            "import { v, type T } from './b'; export const a: T = v;",
        ),
        ("src/a.test.ts", TEST),
    ]);
    let got = selected(&r, "src/b.ts");
    assert!(got.contains("src/a.test.ts"), "selected: {got:?}");
    let a = id_of(&r, "src/a.ts");
    let edge = r.graph.imports(a).next().expect("a.ts has an edge to b.ts");
    let names: Vec<String> = edge
        .symbol_flow
        .as_ref()
        .map(|f| {
            f.names
                .iter()
                .map(|s| s.resolve(&r.interner).to_string())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(names, vec!["v".to_string(), "T".to_string()]);
}

#[test]
fn type_only_selection_unmarked_type_use_stays_runtime() {
    let r = build(&[
        ("src/b.ts", "export type T = number;"),
        (
            "src/a.ts",
            "import { T } from './b'; export const a: T = 1;",
        ),
        ("src/a.test.ts", TEST),
    ]);
    let got = selected(&r, "src/b.ts");
    assert!(got.contains("src/a.test.ts"), "selected: {got:?}");
}
