use std::path::{Path, PathBuf};

use soll_cli_inspect::inspect;
use soll_cli_inspect::output::{FilterPredicate, InspectOptions, StructuralFilter};
use soll_cli_inspect::paths::{inspect_paths, PathLists};
use soll_cli_inspect::traverse::{traverse, traverse_with_depth};
use soll_core::{FileId, MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;

fn build(fs: &MemoryFs, files: &[&str]) -> GraphBuildResult {
    let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &paths,
        root: Path::new("/p"),
        topology: &topology,
        vfs: fs,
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

const FILES: [&str; 7] = [
    "/p/src/e.ts",
    "/p/src/a.ts",
    "/p/src/d.ts",
    "/p/src/b.ts",
    "/p/src/c.ts",
    "/p/src/f.ts",
    "/p/src/h.ts",
];

fn chain_fixture() -> GraphBuildResult {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/src/e.ts",
        "import { a } from './a';\nexport const e = a;",
    );
    fs.add_file(
        "/p/src/a.ts",
        "import { b } from './b';\nexport const a = b;",
    );
    fs.add_file(
        "/p/src/d.ts",
        "import { b } from './b';\nexport const d = b;",
    );
    fs.add_file(
        "/p/src/b.ts",
        "import { c } from './c';\nexport const b = c;",
    );
    fs.add_file(
        "/p/src/c.ts",
        "import { f } from './f';\nexport const c = f;",
    );
    fs.add_file(
        "/p/src/f.ts",
        "import { h } from './h';\nexport const f = h;",
    );
    fs.add_file("/p/src/h.ts", "export const h = 1;");
    build(&fs, &FILES)
}

fn sorted_node_paths(nodes: &[(String, FileId)]) -> Vec<&str> {
    let mut paths: Vec<&str> = nodes.iter().map(|(p, _)| p.as_str()).collect();
    paths.sort_unstable();
    paths
}

fn to_lines(lists: PathLists) -> Vec<String> {
    lists
        .imports
        .into_iter()
        .map(|p| format!("import {p}"))
        .chain(lists.importers.into_iter().map(|p| format!("importer {p}")))
        .collect()
}

fn lines(depth: Option<usize>, filter: &StructuralFilter) -> Vec<String> {
    let result = chain_fixture();
    to_lines(
        inspect_paths("src/b.ts", Path::new("/p"), &result, filter, depth)
            .expect("file is in graph"),
    )
}

#[test]
fn depth_one_keeps_only_direct_neighbours() {
    let result = chain_fixture();
    let sub = traverse_with_depth(
        "src/b.ts",
        Path::new("/p"),
        &result,
        &StructuralFilter::All,
        Some(1),
    )
    .expect("root found");

    assert_eq!(
        sorted_node_paths(&sub.nodes),
        vec!["src/a.ts", "src/b.ts", "src/c.ts", "src/d.ts"]
    );
    assert_eq!(sub.edges.len(), 3);
}

#[test]
fn depth_two_adds_the_next_level() {
    let result = chain_fixture();
    let sub = traverse_with_depth(
        "src/b.ts",
        Path::new("/p"),
        &result,
        &StructuralFilter::All,
        Some(2),
    )
    .expect("root found");

    assert_eq!(
        sorted_node_paths(&sub.nodes),
        vec!["src/a.ts", "src/b.ts", "src/c.ts", "src/d.ts", "src/e.ts", "src/f.ts"]
    );
}

#[test]
fn depth_zero_returns_only_the_root() {
    let result = chain_fixture();
    let sub = traverse_with_depth(
        "src/b.ts",
        Path::new("/p"),
        &result,
        &StructuralFilter::All,
        Some(0),
    )
    .expect("root found");

    assert_eq!(sorted_node_paths(&sub.nodes), vec!["src/b.ts"]);
    assert!(sub.edges.is_empty());
}

#[test]
fn no_depth_equals_the_unlimited_traversal() {
    let result = chain_fixture();
    let unlimited =
        traverse("src/b.ts", Path::new("/p"), &result, &StructuralFilter::All).expect("root found");
    let none = traverse_with_depth(
        "src/b.ts",
        Path::new("/p"),
        &result,
        &StructuralFilter::All,
        None,
    )
    .expect("root found");

    assert_eq!(sorted_node_paths(&unlimited.nodes).len(), 7);
    assert_eq!(
        sorted_node_paths(&unlimited.nodes),
        sorted_node_paths(&none.nodes)
    );
    assert_eq!(unlimited.edges.len(), none.edges.len());
}

#[test]
fn inspect_honors_max_depth_option() {
    let result = chain_fixture();
    let options = InspectOptions {
        max_depth: Some(1),
        ..InspectOptions::default()
    };
    let (data, errors) = inspect("src/b.ts", Path::new("/p"), &result, &options);

    assert!(errors.is_empty());
    let data = data.expect("data present");
    assert_eq!(data.node_count, 4);
    assert_eq!(data.edge_count, 3);
}

#[test]
fn paths_depth_one_lists_direct_lines_sorted() {
    assert_eq!(
        lines(Some(1), &StructuralFilter::All),
        vec!["import src/c.ts", "importer src/a.ts", "importer src/d.ts"]
    );
}

#[test]
fn paths_depth_two_adds_the_next_level() {
    assert_eq!(
        lines(Some(2), &StructuralFilter::All),
        vec![
            "import src/c.ts",
            "import src/f.ts",
            "importer src/a.ts",
            "importer src/d.ts",
            "importer src/e.ts"
        ]
    );
}

#[test]
fn paths_without_depth_lists_the_closure() {
    let out = lines(None, &StructuralFilter::All);
    assert!(out.contains(&"import src/h.ts".to_string()));
    assert_eq!(out.len(), 6);
}

#[test]
fn paths_never_list_the_root() {
    let out = lines(None, &StructuralFilter::All);
    assert!(out.iter().all(|l| !l.ends_with("src/b.ts")));
}

#[test]
fn paths_list_a_mutual_import_in_both_directions() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/src/x.ts",
        "import { y } from './y';\nexport const x = 1;",
    );
    fs.add_file(
        "/p/src/y.ts",
        "import { x } from './x';\nexport const y = 1;",
    );
    let result = build(&fs, &["/p/src/x.ts", "/p/src/y.ts"]);

    let out = inspect_paths(
        "src/x.ts",
        Path::new("/p"),
        &result,
        &StructuralFilter::All,
        Some(1),
    )
    .map(to_lines)
    .expect("file is in graph");

    assert_eq!(out, vec!["import src/y.ts", "importer src/y.ts"]);
}

#[test]
fn paths_apply_the_structural_filter() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/t.ts", "export type T = number;");
    fs.add_file("/p/src/v.ts", "export const v = 1;");
    fs.add_file(
        "/p/src/m.ts",
        "import type { T } from './t';\nimport { v } from './v';\nexport const m: T = v;",
    );
    let result = build(&fs, &["/p/src/t.ts", "/p/src/v.ts", "/p/src/m.ts"]);
    let exclude = StructuralFilter::Exclude(vec![FilterPredicate {
        field: "kind".to_string(),
        value: "TypeOnly".to_string(),
    }]);

    let out = inspect_paths("src/m.ts", Path::new("/p"), &result, &exclude, Some(1))
        .map(to_lines)
        .expect("file is in graph");

    assert_eq!(out, vec!["import src/v.ts"]);
}

#[test]
fn paths_for_a_missing_file_return_none() {
    let result = chain_fixture();
    assert!(inspect_paths(
        "src/missing.ts",
        Path::new("/p"),
        &result,
        &StructuralFilter::All,
        None
    )
    .is_none());
}

fn cycle_fixture() -> GraphBuildResult {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/src/a.ts",
        "import { b } from './b';\nexport const a = b;",
    );
    fs.add_file(
        "/p/src/b.ts",
        "import { c } from './c';\nexport const b = c;",
    );
    fs.add_file(
        "/p/src/c.ts",
        "import { a } from './a';\nexport const c = a;",
    );
    fs.add_file(
        "/p/src/d.ts",
        "import { c } from './c';\nexport const d = c;",
    );
    build(
        &fs,
        &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts", "/p/src/d.ts"],
    )
}

#[test]
fn paths_depth_two_expand_a_file_that_the_forward_pass_reached() {
    let result = cycle_fixture();

    let out = inspect_paths(
        "src/a.ts",
        Path::new("/p"),
        &result,
        &StructuralFilter::All,
        Some(2),
    )
    .map(to_lines)
    .expect("file is in graph");

    assert_eq!(
        out,
        vec![
            "import src/b.ts",
            "import src/c.ts",
            "importer src/b.ts",
            "importer src/c.ts",
            "importer src/d.ts"
        ]
    );
}

#[test]
fn closure_without_depth_contains_an_importer_of_a_file_in_the_cycle() {
    let result = cycle_fixture();

    let sub =
        traverse("src/a.ts", Path::new("/p"), &result, &StructuralFilter::All).expect("root found");

    assert_eq!(
        sorted_node_paths(&sub.nodes),
        vec!["src/a.ts", "src/b.ts", "src/c.ts", "src/d.ts"]
    );
}

#[test]
fn depth_two_collects_each_edge_of_the_cycle_once() {
    let result = cycle_fixture();

    let sub = traverse_with_depth(
        "src/a.ts",
        Path::new("/p"),
        &result,
        &StructuralFilter::All,
        Some(2),
    )
    .expect("root found");

    assert_eq!(sub.edges.len(), 4);
}

#[test]
fn closure_keeps_each_graph_edge_of_two_imports_of_one_module() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/src/a.ts",
        "import { x } from './b';\nimport { y } from './b';\nexport const a = x + y;",
    );
    fs.add_file("/p/src/b.ts", "export const x = 1;\nexport const y = 2;");
    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let sub =
        traverse("src/a.ts", Path::new("/p"), &result, &StructuralFilter::All).expect("root found");
    let a_id = sub
        .nodes
        .iter()
        .find(|(path, _)| path == "src/a.ts")
        .map(|(_, id)| *id)
        .expect("a.ts is a node");

    assert_eq!(sub.edges.len(), result.graph.imports(a_id).count());
}

fn path_lists(imports: &[&str], importers: &[&str]) -> PathLists {
    PathLists {
        imports: imports.iter().map(|p| p.to_string()).collect(),
        importers: importers.iter().map(|p| p.to_string()).collect(),
    }
}

#[test]
fn cap_keeps_the_first_paths_of_each_list_and_counts_the_rest() {
    let mut paths = path_lists(&["a", "b", "c"], &["x", "y"]);

    let omitted = paths.cap(2);

    assert_eq!(paths, path_lists(&["a", "b"], &["x", "y"]));
    assert_eq!((omitted.imports, omitted.importers), (1, 0));
}

#[test]
fn cap_zero_empties_both_lists() {
    let mut paths = path_lists(&["a", "b"], &["x"]);

    let omitted = paths.cap(0);

    assert_eq!(paths, path_lists(&[], &[]));
    assert_eq!((omitted.imports, omitted.importers), (2, 1));
}

#[test]
fn cap_above_the_list_sizes_keeps_every_path() {
    let mut paths = path_lists(&["a"], &["x", "y"]);

    let omitted = paths.cap(usize::MAX);

    assert_eq!(paths, path_lists(&["a"], &["x", "y"]));
    assert_eq!((omitted.imports, omitted.importers), (0, 0));
}
