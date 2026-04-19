//! Tests for GHA workflow affected-set computation.
//!
//! Verifies that workflow files are regular graph nodes (not virtual nodes),
//! that structural diffing identifies modified jobs, and that job-key
//! extraction works correctly.

use soll_core::annotations::Annotations;
use soll_core::gha::{GHA_ALL_JOBS_KEY, GHA_JOB_HASHES_KEY, GHA_NEEDS_GRAPH_KEY};
use soll_core::path::RootRelativePath;
use soll_core::{FileId, GhaJobInfo, Interner};
use soll_graph::{FileNode, ImportGraph};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Test: workflow file IS a graph node (not a virtual node)
// ---------------------------------------------------------------------------

/// Verifies that a workflow file parsed by the GHA parser produces a real
/// `FileNode` in the import graph, with annotations on the node itself rather
/// than virtual sub-nodes.
#[test]
fn gha_affected_workflow_produces_file_node_in_graph() {
    let mut interner = Interner::new();
    let wf_id_raw = interner.intern(".github/workflows/ci.yml");
    let wf_file_id = FileId::new(wf_id_raw);

    // Build annotations that the GHA parser would produce.
    let mut annotations = Annotations::new();
    let all_jobs = vec![
        GhaJobInfo {
            job_key: "build".to_owned(),
            workflow: ".github/workflows/ci.yml".to_owned(),
            needs: vec![],
        },
        GhaJobInfo {
            job_key: "test".to_owned(),
            workflow: ".github/workflows/ci.yml".to_owned(),
            needs: vec!["build".to_owned()],
        },
    ];
    annotations.set(GHA_ALL_JOBS_KEY, &all_jobs);

    let mut job_hashes: HashMap<String, Vec<u8>> = HashMap::new();
    job_hashes.insert("build".to_owned(), vec![1, 2, 3]);
    job_hashes.insert("test".to_owned(), vec![4, 5, 6]);
    annotations.set(GHA_JOB_HASHES_KEY, &job_hashes);

    let mut needs_graph: HashMap<String, Vec<String>> = HashMap::new();
    needs_graph.insert("build".to_owned(), vec![]);
    needs_graph.insert("test".to_owned(), vec!["build".to_owned()]);
    annotations.set(GHA_NEEDS_GRAPH_KEY, &needs_graph);

    // Build a minimal graph with the workflow as a regular node.
    let mut graph = ImportGraph::new();
    let node = FileNode {
        file_id: wf_file_id,
        path: RootRelativePath::new(".github/workflows/ci.yml".to_owned()),
        annotations,
    };
    graph.add_node(node);

    // The workflow file is a real graph node.
    let retrieved = graph
        .node(wf_file_id)
        .expect("workflow must be a graph node");
    assert_eq!(retrieved.path.as_str(), ".github/workflows/ci.yml");

    // Annotations are on the node itself.
    let retrieved_hashes: HashMap<String, Vec<u8>> = retrieved
        .annotations
        .get(GHA_JOB_HASHES_KEY)
        .expect("gha.job_hashes must be present");
    assert_eq!(retrieved_hashes.len(), 2);
    assert!(retrieved_hashes.contains_key("build"));
    assert!(retrieved_hashes.contains_key("test"));
}

// ---------------------------------------------------------------------------
// Test: diff_workflow_jobs identifies changed jobs correctly
// ---------------------------------------------------------------------------

/// Verifies the structural diff function correctly identifies which jobs changed.
#[test]
fn gha_affected_diff_identifies_modified_job() {
    use soll_parser::gha_diff::diff_workflow_jobs;

    let old = r#"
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
"#;
    let new = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build --release
  test:
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#;
    let changed = diff_workflow_jobs(old, new);
    assert_eq!(changed.len(), 1, "only build should be changed");
    assert!(changed.contains("build"), "build job was modified");
}

// ---------------------------------------------------------------------------
// Test: all_workflow_job_keys extracts all keys
// ---------------------------------------------------------------------------

/// Verifies that `all_workflow_job_keys` returns all job keys from a workflow.
#[test]
fn gha_affected_all_job_keys_extracts_all() {
    use soll_parser::gha_diff::all_workflow_job_keys;

    let yaml = r#"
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
  deploy:
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#;
    let keys = all_workflow_job_keys(yaml);
    assert_eq!(keys.len(), 3);
    assert!(keys.contains("build"));
    assert!(keys.contains("test"));
    assert!(keys.contains("deploy"));
}

// ---------------------------------------------------------------------------
// Test: all_workflow_job_keys returns empty for invalid YAML
// ---------------------------------------------------------------------------

/// Verifies fallback: invalid YAML returns empty set of job keys.
#[test]
fn gha_affected_all_job_keys_invalid_yaml_returns_empty() {
    use soll_parser::gha_diff::all_workflow_job_keys;

    let keys = all_workflow_job_keys("not valid yaml {{{");
    assert!(keys.is_empty(), "invalid YAML should produce empty set");
}
