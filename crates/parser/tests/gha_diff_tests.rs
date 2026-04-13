//! Tests for GHA structural diff — per-job change detection.

use soll_parser::gha_diff::diff_workflow_jobs;

#[test]
fn identical_workflows_no_changes() {
    let yaml = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let changed = diff_workflow_jobs(yaml, yaml);
    assert!(changed.is_empty());
}

#[test]
fn modified_job_detected() {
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
    assert_eq!(changed.len(), 1);
    assert!(changed.contains("build"));
}

#[test]
fn added_job_detected() {
    let old = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let new = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  deploy:
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#;
    let changed = diff_workflow_jobs(old, new);
    assert_eq!(changed.len(), 1);
    assert!(changed.contains("deploy"));
}

#[test]
fn removed_job_detected() {
    let old = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  deploy:
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#;
    let new = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let changed = diff_workflow_jobs(old, new);
    assert_eq!(changed.len(), 1);
    assert!(changed.contains("deploy"));
}

#[test]
fn shared_key_change_marks_all_jobs() {
    let old = r#"
on: push
env:
  RUST_LOG: info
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
env:
  RUST_LOG: debug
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
    let changed = diff_workflow_jobs(old, new);
    assert_eq!(changed.len(), 2);
    assert!(changed.contains("build"));
    assert!(changed.contains("test"));
}

#[test]
fn yaml_key_reorder_does_not_change_hash() {
    let old = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    env:
      FOO: bar
    steps:
      - run: cargo build
"#;
    let new = r#"
on: push
jobs:
  build:
    env:
      FOO: bar
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let changed = diff_workflow_jobs(old, new);
    assert!(
        changed.is_empty(),
        "key reordering should not produce a diff"
    );
}

#[test]
fn invalid_old_yaml_marks_all_new_jobs_changed() {
    let old = "not valid yaml {{{";
    let new = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let changed = diff_workflow_jobs(old, new);
    assert!(changed.contains("build"));
}
