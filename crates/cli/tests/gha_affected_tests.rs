//! Tests for GHA workflow structural diffing utilities.
//!
//! Verifies that the diff and job-key extraction functions work correctly
//! for workflow YAML files.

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
