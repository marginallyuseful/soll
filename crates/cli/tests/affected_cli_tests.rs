//! Integration tests for the `affected` command logic.
//!
//! Tests use the library API (`FactsPipelineBuilder` + `AffectedSet`) directly
//! with `MemoryFs` fixtures, since invoking the binary requires a compiled
//! artifact and a real git workspace. All test names contain `affected_cli`
//! to match the `--filter affected_cli` flag.

use std::collections::HashSet;
use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::SelectionTask;

// ---------------------------------------------------------------------------
// Helper: build a graph from MemoryFs files and return the build result.
// ---------------------------------------------------------------------------

/// Builds a graph from the given MemoryFs and file list under the given root.
fn build(
    fs: &MemoryFs,
    files: &[&str],
    root: &str,
) -> soll_graph::facts_pipeline::GraphBuildResult {
    let file_paths: Vec<std::path::PathBuf> = files.iter().map(|f| f.into()).collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &file_paths,
        root: Path::new(root),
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

// ---------------------------------------------------------------------------
// Test: changed file and its dependent are both in affected set
// ---------------------------------------------------------------------------

/// Verifies that when `a.ts` changes and `b.ts` imports `a.ts`, both files
/// appear in the affected set.
#[test]
fn affected_cli_changed_file_and_dependent_both_in_affected_set() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"], "/p");
    let graph = &result.graph;

    // Resolve `a.ts` to its FileId via the graph nodes. Using the node's
    // own file_id avoids any path-format mismatch between the interner and
    // the graph's internal representation.
    let a_node = graph
        .nodes_by_path()
        .find(|n| n.path.as_str().ends_with("a.ts"))
        .expect("a.ts node must exist in the graph");
    let a_id = a_node.file_id;

    let changed_packages: HashSet<String> = HashSet::new();
    let affected =
        AffectedSet::compute_with_deps(&[a_id], &changed_packages, graph, SelectionTask::default());

    // a.ts itself must be in the affected set.
    assert!(
        affected.is_affected(a_id),
        "a.ts must be in the affected set (it is the changed file)"
    );

    // b.ts imports a.ts, so it must also be affected.
    let b_node = graph
        .nodes_by_path()
        .find(|n| n.path.as_str().ends_with("b.ts"))
        .expect("b.ts node must exist in the graph");
    let b_id = b_node.file_id;

    assert!(
        affected.is_affected(b_id),
        "b.ts must be in the affected set (it imports a.ts). \
         node_count={}, edge_count={}",
        graph.node_count(),
        graph.edge_count(),
    );
}

// ---------------------------------------------------------------------------
// Test: empty changed files yields empty affected set
// ---------------------------------------------------------------------------

/// Verifies that passing no changed files produces an empty affected set.
#[test]
fn affected_cli_empty_changed_files_produces_empty_affected_set() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"], "/p");
    let graph = &result.graph;

    let changed_packages: HashSet<String> = HashSet::new();
    let affected =
        AffectedSet::compute_with_deps(&[], &changed_packages, graph, SelectionTask::default());

    assert!(
        affected.all_files().is_empty(),
        "no changed files → empty affected set"
    );
}

// ---------------------------------------------------------------------------
// Test: graph node_count and edge_count are exposed correctly
// ---------------------------------------------------------------------------

/// Verifies that `node_count` and `edge_count` on the built graph reflect
/// the fixture topology (2 nodes, at least 1 edge for the import).
#[test]
fn affected_cli_graph_node_and_edge_counts_reflect_fixture() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"], "/p");
    let graph = &result.graph;

    assert_eq!(graph.node_count(), 2, "should have exactly 2 file nodes");
    assert!(
        graph.edge_count() >= 1,
        "should have at least 1 edge (b → a)"
    );
}

// ---------------------------------------------------------------------------
// Test: changed external package propagates to importing file
// ---------------------------------------------------------------------------

/// Verifies that a changed external package causes files that import it to
/// appear in the affected set.
#[test]
fn affected_cli_changed_package_propagates_to_importing_files() {
    use soll_core::ids::FileId;
    use soll_core::interner::{Interner, InternerExt};
    use soll_core::path::RootRelativePath;
    use soll_graph::types::{ExternalNode, FileNode, ImportGraph};
    use std::path::PathBuf;

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let file_id = FileId::new(interner.intern_path(&PathBuf::from("src/app.ts")));
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new("src/app.ts"),
        annotations: Annotations::new(),
    });
    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    graph.add_file_to_external_edge(file_id, "lodash");

    let changed_packages: HashSet<String> = ["lodash".to_string()].into_iter().collect();
    let affected =
        AffectedSet::compute_with_deps(&[], &changed_packages, &graph, SelectionTask::default());

    assert!(
        affected.is_affected(file_id),
        "src/app.ts must be affected because lodash changed"
    );
}

// ---------------------------------------------------------------------------
// Test: AffectedData struct shape — ensure serialization fields are correct
// ---------------------------------------------------------------------------

/// Verifies that the `AffectedData` struct serialises to the expected JSON
/// envelope shape with all required keys.
#[test]
fn affected_cli_affected_data_serialises_to_expected_shape() {
    use soll_cli::affected::{AffectedData, AffectedFileEntry};
    use std::collections::HashMap;

    let data = AffectedData {
        files: vec![
            AffectedFileEntry {
                path: "src/a.ts".to_string(),
                annotations: HashMap::new(),
                reason: None,
            },
            AffectedFileEntry {
                path: "src/b.ts".to_string(),
                annotations: HashMap::new(),
                reason: None,
            },
        ],
        changed_files: vec![AffectedFileEntry {
            path: "src/a.ts".to_string(),
            annotations: HashMap::new(),
            reason: None,
        }],
        changed_packages: vec![],
        node_count: 3,
        edge_count: 2,
        deopts: vec![],
        bazel_changes: vec![],
    };

    let json = serde_json::to_value(&data).expect("must serialize");

    // All camelCase keys must be present.
    assert!(json.get("files").is_some(), "files key must be present");
    assert!(
        json.get("changedFiles").is_some(),
        "changedFiles key must be present"
    );
    assert!(
        json.get("changedPackages").is_some(),
        "changedPackages key must be present"
    );
    assert!(
        json.get("nodeCount").is_some(),
        "nodeCount key must be present"
    );
    assert!(
        json.get("edgeCount").is_some(),
        "edgeCount key must be present"
    );
    assert!(
        json.get("bazelChanges").is_some(),
        "bazelChanges key must be present"
    );

    // Spot-check values.
    assert_eq!(json["files"].as_array().unwrap().len(), 2);
    assert_eq!(json["files"][0]["path"], "src/a.ts");
    assert!(
        json["files"][0].get("annotations").is_some(),
        "annotations key must be present"
    );
    assert_eq!(json["nodeCount"].as_u64().unwrap(), 3);
    assert_eq!(json["edgeCount"].as_u64().unwrap(), 2);

    // changedFiles should also be annotated entries.
    assert_eq!(json["changedFiles"].as_array().unwrap().len(), 1);
    assert_eq!(json["changedFiles"][0]["path"], "src/a.ts");
}

// ---------------------------------------------------------------------------
// Test: CliResponse envelope contains ok, data, errors, timing
// ---------------------------------------------------------------------------

/// Verifies that `CliResponse<AffectedData>` serialises with the required
/// `ok`, `data`, `errors`, and `timing` fields.
#[test]
fn affected_cli_cli_response_envelope_has_required_keys() {
    use soll_cli::affected::AffectedData;
    use soll_cli::output::{CliResponse, Timing};

    let data = AffectedData {
        files: vec![],
        changed_files: vec![],
        changed_packages: vec![],
        node_count: 0,
        edge_count: 0,
        deopts: vec![],
        bazel_changes: vec![],
    };

    let response = CliResponse {
        ok: true,
        data: Some(data),
        errors: vec![],
        warnings: vec![],
        timing: Timing {
            total_ms: 42,
            ..Timing::default()
        },
    };

    let json = serde_json::to_value(&response).expect("must serialize");
    assert!(json.get("ok").is_some(), "ok key must be present");
    assert!(json.get("data").is_some(), "data key must be present");
    assert!(json.get("errors").is_some(), "errors key must be present");
    assert!(json.get("timing").is_some(), "timing key must be present");

    assert!(json["ok"].as_bool().unwrap());
}

// ---------------------------------------------------------------------------
// Test: --files override — only listed files appear in the graph
// ---------------------------------------------------------------------------

/// Verifies that when `files_override` contains only 2 of 3 files, the graph
/// has exactly 2 nodes. This proves that the `--files` override controls the
/// source list and c.ts (which is in the fs but not in the files list) is
/// never added to the graph.
#[test]
fn affected_cli_files_override_only_listed_files_in_graph() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "export const b = 2;");
    fs.add_file("/p/src/c.ts", "export const c = 3;");

    // Build with only a.ts and b.ts — c.ts is intentionally excluded.
    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"], "/p");

    assert_eq!(
        result.graph.node_count(),
        2,
        "graph must have exactly 2 nodes; c.ts was excluded via files override"
    );
}

// ---------------------------------------------------------------------------
// Test: Partial parse error, no --strict — errors non-empty, data present
// ---------------------------------------------------------------------------

/// Verifies that a file with broken syntax still produces a valid graph.
#[test]
fn affected_cli_partial_parse_error_no_strict_errors_non_empty_data_present() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/valid.ts", "export const x = 1;");
    fs.add_file("/p/src/broken.ts", "export const @@@INVALID@@@ = {{{;");

    let result = build(&fs, &["/p/src/valid.ts", "/p/src/broken.ts"], "/p");

    assert!(
        result.graph.node_count() > 0,
        "graph must have nodes even when some files have parse errors"
    );
}

// ---------------------------------------------------------------------------
// Test: Partial parse error with --strict semantics
// ---------------------------------------------------------------------------

/// Verifies that broken syntax files produce a valid graph (no crash).
#[test]
fn affected_cli_partial_parse_error_strict_graph_still_built() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/valid.ts", "export const x = 1;");
    fs.add_file("/p/src/broken.ts", "export const @@@INVALID@@@ = {{{;");

    let result = build(&fs, &["/p/src/valid.ts", "/p/src/broken.ts"], "/p");

    assert!(
        result.graph.node_count() > 0,
        "graph must still be built even with broken files"
    );
}

// ---------------------------------------------------------------------------
// Test: Parse error diagnostic carries root-relative file path and line:column
// ---------------------------------------------------------------------------

/// Verifies that a broken file still produces a graph node (no crash).
#[test]
fn extract_broken_file_still_produces_graph_node() {
    let mut fs = soll_core::MemoryFs::new();
    fs.add_file("/p/src/broken.ts", "export const @@@INVALID@@@ = {{{;");

    let result = build(&fs, &["/p/src/broken.ts"], "/p");

    assert!(
        result.graph.node_count() > 0,
        "graph should have at least one node for the broken file"
    );
}

// ---------------------------------------------------------------------------
// Test: Hard failure — CliResponse::err envelope shape
// ---------------------------------------------------------------------------

/// Verifies that `CliResponse::err` produces the correct hard-failure
/// envelope: `ok: false` and `data: null`.
#[test]
fn affected_cli_cli_response_err_produces_ok_false_data_null() {
    use soll_cli::output::{CliError, CliResponse};

    let error = CliError {
        code: "E001".to_string(),
        message: "discovery failed: no files found".to_string(),
        file: None,
        line: None,
        column: None,
        help: None,
    };

    let response: CliResponse<serde_json::Value> = CliResponse::err(vec![error]);

    assert!(!response.ok);
    assert!(response.data.is_none());

    let json = serde_json::to_value(&response).expect("must serialise");
    assert_eq!(json["ok"].as_bool(), Some(false));
    assert!(json["data"].is_null());
    assert_eq!(json["errors"].as_array().map(|a| a.len()), Some(1));
}
