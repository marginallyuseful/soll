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

#[allow(clippy::disallowed_methods)]
fn id_of(result: &GraphBuildResult, path: &str) -> FileId {
    result
        .graph
        .nodes()
        .find(|n| n.path.as_str() == path)
        .unwrap_or_else(|| panic!("{path} must be a node"))
        .file_id
}

#[allow(clippy::disallowed_methods)]
fn selected(result: &GraphBuildResult, changed: &str, task: SelectionTask) -> HashSet<String> {
    let affected = AffectedSet::compute(&[id_of(result, changed)], &result.graph, task);
    result
        .graph
        .nodes()
        .filter(|n| affected.is_affected(n.file_id))
        .map(|n| n.path.as_str().to_string())
        .collect()
}

fn single_barrel() -> GraphBuildResult {
    build(&[
        ("src/a.ts", "export const a = 1;"),
        ("src/b.ts", "export const b = 2;"),
        (
            "src/index.ts",
            "export { a } from './a';\nexport { b } from './b';",
        ),
        ("src/a.test.ts", "import { a } from './index';\na;"),
    ])
}

fn nested_barrel() -> GraphBuildResult {
    build(&[
        ("src/lib/one/a.ts", "export const a = 1;"),
        ("src/lib/one/index.ts", "export { a } from './a';"),
        ("src/lib/two/b.ts", "export const b = 2;"),
        ("src/lib/two/index.ts", "export { b } from './b';"),
        (
            "src/lib/index.ts",
            "export { a } from './one';\nexport { b } from './two';",
        ),
        ("src/a.test.ts", "import { a } from './lib';\na;"),
    ])
}

fn direct_import() -> GraphBuildResult {
    build(&[
        ("src/a.ts", "export const a = 1;"),
        ("src/b.ts", "export const b = 2;"),
        ("src/a.test.ts", "import { a } from './a';\na;"),
    ])
}

#[test]
fn barrel_test_selection_test_task_selects_a_test_through_an_unread_barrel_export() {
    let r = single_barrel();
    let got = selected(&r, "src/b.ts", SelectionTask::Test);
    assert!(got.contains("src/index.ts"), "selected: {got:?}");
    assert!(got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn barrel_test_selection_typecheck_task_prunes_an_unread_barrel_export() {
    let r = single_barrel();
    let got = selected(&r, "src/b.ts", SelectionTask::Typecheck);
    assert!(got.contains("src/index.ts"), "selected: {got:?}");
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn barrel_test_selection_default_task_prunes_an_unread_barrel_export() {
    let r = single_barrel();
    let got = selected(&r, "src/b.ts", SelectionTask::default());
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn barrel_test_selection_both_tasks_select_a_test_that_reads_the_changed_export() {
    let r = single_barrel();
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let got = selected(&r, "src/a.ts", task);
        assert!(got.contains("src/a.test.ts"), "{task:?} selected: {got:?}");
    }
}

#[test]
fn barrel_test_selection_test_task_selects_a_test_through_a_nested_barrel() {
    let r = nested_barrel();
    let got = selected(&r, "src/lib/two/b.ts", SelectionTask::Test);
    assert!(got.contains("src/lib/two/index.ts"), "selected: {got:?}");
    assert!(got.contains("src/lib/index.ts"), "selected: {got:?}");
    assert!(got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn barrel_test_selection_typecheck_task_prunes_a_nested_barrel() {
    let r = nested_barrel();
    let got = selected(&r, "src/lib/two/b.ts", SelectionTask::Typecheck);
    assert!(got.contains("src/lib/index.ts"), "selected: {got:?}");
    assert!(!got.contains("src/a.test.ts"), "selected: {got:?}");
}

#[test]
fn barrel_test_selection_direct_import_is_the_same_for_both_tasks() {
    let r = direct_import();
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let hit = selected(&r, "src/a.ts", task);
        assert!(hit.contains("src/a.test.ts"), "{task:?} selected: {hit:?}");
        let miss = selected(&r, "src/b.ts", task);
        assert!(
            !miss.contains("src/a.test.ts"),
            "{task:?} selected: {miss:?}"
        );
    }
}

fn deopt_package_barrel() -> GraphBuildResult {
    build(&[
        ("lib/b.ts", "export const b = 2;"),
        ("src/c.ts", "export const c = 3;"),
        (
            "src/index.ts",
            "export { b } from '../lib/b';\nexport { c } from './c';",
        ),
        ("src/c.test.ts", "import { c } from './index';\nc;"),
    ])
}

fn selected_after_package_deopt(result: &GraphBuildResult, task: SelectionTask) -> HashSet<String> {
    let mut affected = AffectedSet::compute(&[], &result.graph, task);
    let deopts = vec![soll_lockfile::manifest::Deopt {
        reason: "package.json change".to_string(),
        path: "lib/package.json".to_string(),
        scope: soll_lockfile::manifest::DeoptScope::Package("lib".to_string()),
        kind: soll_lockfile::manifest::ManifestKind::PackageJson,
        precise: false,
    }];
    affected.apply_deopts(&result.graph, &deopts);
    result
        .graph
        .nodes_by_path()
        .filter(|n| affected.is_affected(n.file_id))
        .map(|n| n.path.as_str().to_string())
        .collect()
}

#[test]
fn barrel_test_selection_test_task_selects_a_test_through_a_barrel_after_a_package_deopt() {
    let r = deopt_package_barrel();
    let got = selected_after_package_deopt(&r, SelectionTask::Test);
    assert!(got.contains("src/index.ts"), "selected: {got:?}");
    assert!(got.contains("src/c.test.ts"), "selected: {got:?}");
}

#[test]
fn barrel_test_selection_typecheck_task_prunes_a_barrel_after_a_package_deopt() {
    let r = deopt_package_barrel();
    let got = selected_after_package_deopt(&r, SelectionTask::Typecheck);
    assert!(got.contains("src/index.ts"), "selected: {got:?}");
    assert!(!got.contains("src/c.test.ts"), "selected: {got:?}");
}

#[test]
fn compute_for_tests_selects_a_test_through_a_barrel_for_a_module_it_does_not_import() {
    let r = single_barrel();
    let affected = AffectedSet::compute_for_tests(&[id_of(&r, "src/b.ts")], &r.graph);
    assert!(
        affected.is_affected(id_of(&r, "src/a.test.ts")),
        "src/a.test.ts must be selected"
    );
}
