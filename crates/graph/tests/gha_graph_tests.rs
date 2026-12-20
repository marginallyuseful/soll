//! Tests for GitHub Actions annotation propagation in the import graph.
//!
//! Verifies that GitHub Actions workflow files produce file-level nodes in the
//! graph, that annotations from the parser are propagated onto graph nodes, and
//! that `uses:` creates edges from the workflow file node to action file nodes.

use std::path::Path;

use soll_core::config::SollConfig;
use soll_core::gha::{GhaJobInfo, GHA_ALL_JOBS, GHA_NEEDS_GRAPH};
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::compose::{compose_pipeline, PluginReducers};
use soll_graph::reducer::builtins::gha::GhaReducer;
use soll_graph::types::EdgeKind;

/// Builds a [`PluginReducers`] containing only the GHA specifier reducer.
fn gha_plugin_reducers() -> PluginReducers {
    PluginReducers {
        early_specifier_reducers: vec![Box::new(GhaReducer)],
        late_specifier_reducers: vec![],
        graph_reducers: vec![],
        enrichment_reducers: vec![],
    }
}

/// Convenience helper that builds a graph from in-memory files.
fn build_gha_graph(
    fs: &MemoryFs,
    files: &[&str],
    root: &str,
) -> soll_graph::facts_pipeline::GraphBuildResult {
    let file_paths: Vec<std::path::PathBuf> = files.iter().map(|f| f.into()).collect();
    let topology = WorkspaceTopology::empty();
    let input = soll_graph::facts_pipeline::PipelineInput {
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
    let (result, _timing) = soll_graph::facts_pipeline::FactsPipelineBuilder::new()
        .with_pipeline(compose_pipeline(
            &SollConfig::default(),
            gha_plugin_reducers(),
        ))
        .build(&input, &mut soll_graph::reducer::cache::ReducerCache::new());
    result
}

#[test]
fn gha_workflow_produces_single_file_node() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  test:
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#,
    );

    let result = build_gha_graph(&fs, &["/p/.github/workflows/ci.yml"], "/p");
    let graph = &result.graph;

    // The workflow file itself IS a graph node.
    let file_node = graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml");
    assert!(
        file_node.is_some(),
        "workflow file must have its own graph node"
    );

    // No fragment nodes (paths containing '#') should exist.
    let hash_nodes: Vec<_> = graph
        .nodes_by_path()
        .filter(|n| n.path.as_str().contains('#'))
        .collect();
    assert!(
        hash_nodes.is_empty(),
        "no fragment nodes (with '#') should exist, found: {:?}",
        hash_nodes
            .iter()
            .map(|n| n.path.as_str())
            .collect::<Vec<_>>()
    );
}

#[test]
fn gha_workflow_node_carries_annotations() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    needs: lint
    steps:
      - run: cargo build
  lint:
    runs-on: ubuntu-latest
    steps:
      - run: cargo clippy
"#,
    );

    let result = build_gha_graph(&fs, &["/p/.github/workflows/ci.yml"], "/p");
    let graph = &result.graph;

    let file_node = graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml")
        .expect("workflow file node must exist");

    // gha.all_jobs annotation must be present with both jobs.
    let all_jobs: Vec<GhaJobInfo> = file_node
        .annotations
        .get(&GHA_ALL_JOBS)
        .expect("gha.all_jobs annotation must exist on workflow node");
    let job_keys: Vec<&str> = all_jobs.iter().map(|j| j.job_key.as_str()).collect();
    assert!(job_keys.contains(&"build"), "all_jobs must contain 'build'");
    assert!(job_keys.contains(&"lint"), "all_jobs must contain 'lint'");

    // gha.needs_graph annotation must be present.
    let needs_graph: std::collections::HashMap<String, Vec<String>> = file_node
        .annotations
        .get(&GHA_NEEDS_GRAPH)
        .expect("gha.needs_graph annotation must exist on workflow node");
    assert_eq!(
        needs_graph.get("build").map(|v| v.as_slice()),
        Some(["lint".to_string()].as_slice()),
        "build must need lint in needs_graph"
    );
}

#[test]
fn gha_uses_local_action_creates_edge_from_workflow_file() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: ./.github/actions/mise
"#,
    );
    fs.add_file(
        "/p/.github/actions/mise/action.yml",
        r#"
name: Setup mise
description: Install mise
runs:
  using: composite
  steps:
    - run: curl https://mise.run | sh
"#,
    );

    let result = build_gha_graph(
        &fs,
        &[
            "/p/.github/workflows/ci.yml",
            "/p/.github/actions/mise/action.yml",
        ],
        "/p",
    );
    let graph = &result.graph;

    // The workflow file node must exist.
    let workflow_node = graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml")
        .expect("workflow file node must exist");

    let action_node = graph
        .nodes_by_path()
        .find(|n| n.path.as_str() == ".github/actions/mise/action.yml")
        .expect("action file node must exist");

    // Edge from workflow file to composite action — verify edge exists and is Resolved.
    let edges: Vec<_> = graph
        .imports(workflow_node.file_id)
        .filter(|e| e.to == action_node.file_id)
        .collect();
    assert_eq!(
        edges.len(),
        1,
        "exactly one edge from workflow file to action"
    );
    assert_eq!(
        edges[0].kind,
        EdgeKind::Resolved,
        "uses edge should be Resolved"
    );
}
