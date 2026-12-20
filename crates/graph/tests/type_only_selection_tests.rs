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
        .nodes_by_path()
        .find(|n| n.path.as_str().ends_with(suffix))
        .unwrap_or_else(|| panic!("{suffix} must be a node"))
        .file_id
}

fn selected(result: &GraphBuildResult, changed: &str) -> HashSet<String> {
    let changed_id = id_of(result, changed);
    let affected = AffectedSet::compute(&[changed_id], &result.graph, SelectionTask::Test);
    result
        .graph
        .nodes_by_path()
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

fn verbatim_project(flag: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "tsconfig.json",
            format!("{{\"compilerOptions\":{{{flag}}}}}"),
        ),
        ("src/b.ts", "export type T = number;".to_string()),
        (
            "src/a.ts",
            "import { type T } from './b'; export const a: T = 1;".to_string(),
        ),
        ("src/c.ts", "export { type T } from './b';".to_string()),
        ("src/a.test.ts", TEST.to_string()),
        ("src/c.test.ts", "import './c';".to_string()),
    ]
}

fn build_owned(files: &[(&str, String)]) -> GraphBuildResult {
    let borrowed: Vec<(&str, &str)> = files.iter().map(|(p, c)| (*p, c.as_str())).collect();
    build(&borrowed)
}

#[test]
fn type_only_selection_verbatim_module_syntax_keeps_inline_import_as_side_effect() {
    let r = build_owned(&verbatim_project("\"verbatimModuleSyntax\":true"));
    let a = id_of(&r, "src/a.ts");
    let edge = r.graph.imports(a).next().expect("a.ts has an edge to b.ts");
    assert_eq!(edge.kind, soll_graph::types::EdgeKind::SideEffect);
    assert!(!edge.is_type_only);
    let got = selected(&r, "src/b.ts");
    assert!(got.contains("src/a.test.ts"), "selected: {got:?}");
    assert!(got.contains("src/c.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_preserve_value_imports_keeps_inline_import_as_side_effect() {
    let r = build_owned(&verbatim_project(
        "\"preserveValueImports\":true,\"isolatedModules\":true",
    ));
    let a = id_of(&r, "src/a.ts");
    let edge = r.graph.imports(a).next().expect("a.ts has an edge to b.ts");
    assert_eq!(edge.kind, soll_graph::types::EdgeKind::SideEffect);
    let got = selected(&r, "src/b.ts");
    assert!(got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_inline_import_without_verbatim_is_marked_type_only() {
    let r = build_owned(&verbatim_project("\"strict\":true"));
    let a = id_of(&r, "src/a.ts");
    let edge = r.graph.imports(a).next().expect("a.ts has an edge to b.ts");
    assert_eq!(edge.kind, soll_graph::types::EdgeKind::Resolved);
    assert!(edge.is_type_only);
    let got = selected(&r, "src/b.ts");
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
    assert!(!got.contains("src/c.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_verbatim_in_extended_config_applies() {
    let mut files = verbatim_project("\"extends\":\"./base.json\"");
    files[0].1 = "{\"extends\":\"./base.json\"}".to_string();
    files.push((
        "base.json",
        "{\n// comment\n\"compilerOptions\":{\"verbatimModuleSyntax\":true}}".to_string(),
    ));
    let r = build_owned(&files);
    let got = selected(&r, "src/b.ts");
    assert!(got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_explicit_type_import_is_erased_under_verbatim() {
    let r = build_owned(&[
        (
            "tsconfig.json",
            "{\"compilerOptions\":{\"verbatimModuleSyntax\":true}}".to_string(),
        ),
        ("src/b.ts", "export type T = number;".to_string()),
        (
            "src/a.ts",
            "import type { T } from './b'; export const a: T = 1;".to_string(),
        ),
        ("src/a.test.ts", TEST.to_string()),
    ]);
    let got = selected(&r, "src/b.ts");
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_typecheck_task_keeps_every_edge() {
    let r = build(&[
        ("src/b.ts", "export type T = number;"),
        (
            "src/a.ts",
            "import type { T } from './b'; export const a: T = 1;",
        ),
        (
            "src/d.ts",
            "import { type T } from './b'; export const d: T = 1;",
        ),
        ("src/e.ts", "export type { T } from './b';"),
        ("src/a.test.ts", TEST),
        ("src/d.test.ts", "import { d } from './d'; d;"),
        ("src/e.test.ts", "import './e';"),
    ]);
    let b = id_of(&r, "src/b.ts");
    let affected = AffectedSet::compute(&[b], &r.graph, SelectionTask::Typecheck);
    for file in [
        "src/a.test.ts",
        "src/d.test.ts",
        "src/e.test.ts",
        "src/a.ts",
    ] {
        assert!(
            affected.is_affected(id_of(&r, file)),
            "{file} must be selected"
        );
    }
    let test = AffectedSet::compute(&[b], &r.graph, SelectionTask::Test);
    assert!(!test.is_affected(id_of(&r, "src/a.test.ts")));
    assert!(!test.is_affected(id_of(&r, "src/d.test.ts")));
    assert!(!test.is_affected(id_of(&r, "src/e.test.ts")));
}

const ALL_EDGES: &[(&str, &str)] = &[
    ("src/b.ts", "export type T = number;"),
    (
        "src/a.ts",
        "import type { T } from './b'; export const a: T = 1;",
    ),
    (
        "src/d.ts",
        "import { type T } from './b'; export const d: T = 1;",
    ),
    ("src/e.ts", "export type { T } from './b';"),
    ("src/a.test.ts", TEST),
    ("src/d.test.ts", "import { d } from './d'; d;"),
    ("src/e.test.ts", "import './e';"),
];

#[test]
fn type_only_selection_default_task_keeps_every_edge() {
    let r = build(ALL_EDGES);
    let b = id_of(&r, "src/b.ts");
    let affected = AffectedSet::compute(&[b], &r.graph, SelectionTask::default());
    for file in ["src/a.test.ts", "src/d.test.ts", "src/e.test.ts"] {
        assert!(
            affected.is_affected(id_of(&r, file)),
            "{file} must be selected"
        );
    }
    assert_eq!(SelectionTask::default(), SelectionTask::Typecheck);
}

#[test]
fn type_only_selection_default_deps_entry_point_keeps_every_edge() {
    let r = build(ALL_EDGES);
    let b = id_of(&r, "src/b.ts");
    let affected =
        AffectedSet::compute_with_deps(&[b], &HashSet::new(), &r.graph, SelectionTask::default());
    for file in ["src/a.test.ts", "src/d.test.ts", "src/e.test.ts"] {
        assert!(
            affected.is_affected(id_of(&r, file)),
            "{file} must be selected"
        );
    }
}

#[test]
fn type_only_selection_test_task_drops_the_edges_through_the_deps_entry_point() {
    let r = build(ALL_EDGES);
    let b = id_of(&r, "src/b.ts");
    let affected =
        AffectedSet::compute_with_deps(&[b], &HashSet::new(), &r.graph, SelectionTask::Test);
    for file in ["src/a.test.ts", "src/d.test.ts", "src/e.test.ts"] {
        assert!(
            !affected.is_affected(id_of(&r, file)),
            "{file} must not be selected"
        );
    }
}

#[test]
fn type_only_selection_task_names_parse() {
    assert_eq!("test".parse::<SelectionTask>(), Ok(SelectionTask::Test));
    assert_eq!(
        "typecheck".parse::<SelectionTask>(),
        Ok(SelectionTask::Typecheck)
    );
    assert!("build".parse::<SelectionTask>().is_err());
}

fn verbatim_barrel_project() -> Vec<(&'static str, String)> {
    vec![
        (
            "tsconfig.json",
            "{\"compilerOptions\":{\"verbatimModuleSyntax\":true}}".to_string(),
        ),
        ("src/x.ts", "export const x = 1;".to_string()),
        ("src/y.ts", "export type Y = number;".to_string()),
        (
            "src/index.ts",
            "export { x } from './x'; export type { Y } from './y';".to_string(),
        ),
        (
            "src/reader.ts",
            "import { x } from './index'; export const r = x;".to_string(),
        ),
        (
            "src/type_user.ts",
            "import { type Y } from './index'; export const t: Y = 1;".to_string(),
        ),
        (
            "src/reader.test.ts",
            "import { r } from './reader'; r;".to_string(),
        ),
        (
            "src/type_user.test.ts",
            "import { t } from './type_user'; t;".to_string(),
        ),
    ]
}

fn selected_for(result: &GraphBuildResult, changed: &str, task: SelectionTask) -> HashSet<String> {
    let affected = AffectedSet::compute(&[id_of(result, changed)], &result.graph, task);
    result
        .graph
        .nodes_by_path()
        .filter(|n| affected.is_affected(n.file_id))
        .map(|n| n.path.as_str().to_string())
        .collect()
}

#[test]
fn type_only_selection_default_task_prunes_through_a_barrel_under_verbatim_module_syntax() {
    let r = build_owned(&verbatim_barrel_project());
    let got = selected_for(&r, "src/x.ts", SelectionTask::default());
    assert!(got.contains("src/reader.ts"), "selected: {got:?}");
    assert!(got.contains("src/reader.test.ts"), "selected: {got:?}");
    assert!(!got.contains("src/type_user.ts"), "selected: {got:?}");
    assert!(!got.contains("src/type_user.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_test_task_reads_every_export_of_a_kept_inline_import() {
    let r = build_owned(&verbatim_barrel_project());
    let got = selected_for(&r, "src/x.ts", SelectionTask::Test);
    assert!(got.contains("src/reader.test.ts"), "selected: {got:?}");
    assert!(got.contains("src/type_user.ts"), "selected: {got:?}");
    assert!(got.contains("src/type_user.test.ts"), "selected: {got:?}");
}

#[test]
fn type_only_selection_solution_style_tsconfig_keeps_the_inline_import_for_the_test_task() {
    let r = build_owned(&[
        (
            "tsconfig.json",
            "{\"files\":[],\"references\":[{\"path\":\"./tsconfig.app.json\"}]}".to_string(),
        ),
        (
            "tsconfig.app.json",
            "{\"compilerOptions\":{\"verbatimModuleSyntax\":true}}".to_string(),
        ),
        ("src/b.ts", "export type T = number;".to_string()),
        (
            "src/a.ts",
            "import { type T } from './b'; export const a: T = 1;".to_string(),
        ),
        ("src/a.test.ts", TEST.to_string()),
    ]);
    let got = selected(&r, "src/b.ts");
    assert!(got.contains("src/a.test.ts"), "selected: {got:?}");
    let a = id_of(&r, "src/a.ts");
    let edge = r.graph.imports(a).next().expect("a.ts has an edge to b.ts");
    assert_eq!(edge.kind, soll_graph::types::EdgeKind::SideEffect);
}

#[test]
fn type_only_selection_resolved_and_unresolved_inline_edges_share_one_representation() {
    let r = build(&[
        ("src/b.ts", "export type T = number;"),
        (
            "src/a.ts",
            "import { type T } from './b'; import { type U } from './missing'; export const a = 1;",
        ),
    ]);
    let a = id_of(&r, "src/a.ts");
    let edges: Vec<_> = r.graph.imports(a).collect();
    assert_eq!(edges.len(), 2, "edges: {edges:?}");
    assert!(edges.iter().all(|e| e.is_type_only), "edges: {edges:?}");
}
