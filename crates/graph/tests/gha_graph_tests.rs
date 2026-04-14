//! Tests for virtual node expansion in the import graph.
//!
//! Verifies that GitHub Actions workflow files produce virtual nodes (not
//! file-level nodes) in the graph, that `needs:` creates resolved edges
//! between virtual nodes, and that `uses:` creates edges from virtual nodes
//! to action file nodes.

use std::collections::HashSet;
use std::path::Path;

use soll_core::gha::{GhaJobInfo, GHA_JOB_KEY};
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::types::EdgeKind;
use soll_graph::AffectedSet;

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
        .build(&input, &mut soll_graph::reducer::cache::ReducerCache::new());
    result
}

#[test]
fn gha_workflow_produces_virtual_nodes_not_file_node() {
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

    let build_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build");
    assert!(build_node.is_some(), "build virtual node must exist");

    let test_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#test");
    assert!(test_node.is_some(), "test virtual node must exist");

    // Workflow file itself should NOT have a node.
    let file_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml");
    assert!(
        file_node.is_none(),
        "workflow file should not have its own node"
    );
}

#[test]
fn gha_virtual_node_carries_gha_job_annotation() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  deploy:
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#,
    );

    let result = build_gha_graph(&fs, &["/p/.github/workflows/ci.yml"], "/p");
    let node = result
        .graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#deploy")
        .expect("deploy node must exist");

    let info: GhaJobInfo = node
        .annotations
        .get(GHA_JOB_KEY)
        .expect("gha.job annotation must exist");
    assert_eq!(info.job_key, "deploy");
}

#[test]
fn gha_needs_creates_resolved_edge_between_virtual_nodes() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  scope:
    runs-on: ubuntu-latest
    steps:
      - run: echo scope
  build:
    needs: scope
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#,
    );

    let result = build_gha_graph(&fs, &["/p/.github/workflows/ci.yml"], "/p");
    let graph = &result.graph;

    let scope_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#scope")
        .expect("scope node must exist");

    let build_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build")
        .expect("build node must exist");

    // build imports scope via needs — verify the edge exists and is Resolved.
    let edges: Vec<_> = graph
        .imports(build_node.file_id)
        .filter(|e| e.to == scope_node.file_id)
        .collect();
    assert_eq!(edges.len(), 1, "exactly one edge from build to scope");
    assert_eq!(
        edges[0].kind,
        EdgeKind::Resolved,
        "needs edge should be Resolved"
    );
}

#[test]
fn gha_affected_set_propagates_through_needs() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  scope:
    runs-on: ubuntu-latest
    steps:
      - run: echo scope
  build:
    needs: scope
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#,
    );

    let result = build_gha_graph(&fs, &["/p/.github/workflows/ci.yml"], "/p");
    let graph = &result.graph;

    let scope_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#scope")
        .expect("scope node must exist");

    let build_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build")
        .expect("build node must exist");

    let changed_packages: HashSet<String> = HashSet::new();
    let affected = AffectedSet::compute_with_deps(&[scope_node.file_id], &changed_packages, graph);

    assert!(
        affected.is_affected(scope_node.file_id),
        "scope must be affected (changed)"
    );
    assert!(
        affected.is_affected(build_node.file_id),
        "build must be affected (needs scope)"
    );
}

#[test]
fn gha_uses_local_action_creates_edge_to_action_file() {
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

    let build_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build")
        .expect("build virtual node must exist");

    let action_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/actions/mise/action.yml")
        .expect("action file node must exist");

    // build step uses the composite action — verify edge exists and is Resolved.
    let edges: Vec<_> = graph
        .imports(build_node.file_id)
        .filter(|e| e.to == action_node.file_id)
        .collect();
    assert_eq!(edges.len(), 1, "exactly one edge from build to action");
    assert_eq!(
        edges[0].kind,
        EdgeKind::Resolved,
        "uses edge should be Resolved"
    );
}

#[test]
fn gha_needs_list_creates_edges_to_all_dependencies() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - run: echo lint
  test:
    runs-on: ubuntu-latest
    steps:
      - run: echo test
  deploy:
    needs: [lint, test]
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#,
    );

    let result = build_gha_graph(&fs, &["/p/.github/workflows/ci.yml"], "/p");
    let graph = &result.graph;

    let lint_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#lint")
        .expect("lint node must exist");

    let test_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#test")
        .expect("test node must exist");

    let deploy_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#deploy")
        .expect("deploy node must exist");

    // deploy needs both lint and test.
    let deploy_edges: Vec<_> = graph.imports(deploy_node.file_id).collect();
    let targets: HashSet<_> = deploy_edges.iter().map(|e| e.to).collect();
    assert!(
        targets.contains(&lint_node.file_id),
        "deploy must have edge to lint"
    );
    assert!(
        targets.contains(&test_node.file_id),
        "deploy must have edge to test"
    );
    assert!(
        deploy_edges.iter().all(|e| e.kind == EdgeKind::Resolved),
        "all needs edges should be Resolved"
    );
}
