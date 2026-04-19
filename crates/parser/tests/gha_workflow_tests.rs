//! Tests for GitHubActionsParser -- workflow file parsing into annotations.

use std::collections::HashMap;

use soll_core::gha::{
    GhaJobInfo, GHA_ALL_JOBS_KEY, GHA_JOB_HASHES_KEY, GHA_JOB_USES_KEY, GHA_NEEDS_GRAPH_KEY,
};
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::GitHubActionsParser;

fn parse_workflow(source: &str) -> (soll_parser::ParsedFile, Interner, DiagnosticBag) {
    let parser = GitHubActionsParser::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new(".github/workflows/ci.yml");
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

#[test]
fn workflow_produces_no_virtual_nodes() {
    let yaml = r#"
name: CI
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
    let (parsed, _, _) = parse_workflow(yaml);
    assert!(
        parsed.virtual_nodes.is_empty(),
        "workflow must produce no virtual nodes"
    );
}

#[test]
fn workflow_has_all_jobs_annotation() {
    let yaml = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  test:
    needs: build
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    let all_jobs: Vec<GhaJobInfo> = parsed
        .annotations
        .get(GHA_ALL_JOBS_KEY)
        .expect("gha.all_jobs annotation must exist");
    assert_eq!(all_jobs.len(), 2);

    let job_keys: Vec<&str> = all_jobs.iter().map(|j| j.job_key.as_str()).collect();
    assert!(job_keys.contains(&"build"));
    assert!(job_keys.contains(&"test"));

    // Verify workflow path is set correctly.
    for job in &all_jobs {
        assert_eq!(job.workflow, ".github/workflows/ci.yml");
    }

    // Verify needs are populated on the test job.
    let test_job = all_jobs.iter().find(|j| j.job_key == "test").unwrap();
    assert_eq!(test_job.needs, vec!["build"]);
}

#[test]
fn workflow_has_needs_graph_annotation() {
    let yaml = r#"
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
  test:
    needs: [scope, build]
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    let needs_graph: HashMap<String, Vec<String>> = parsed
        .annotations
        .get(GHA_NEEDS_GRAPH_KEY)
        .expect("gha.needs_graph annotation must exist");

    assert_eq!(needs_graph.len(), 3);
    assert!(needs_graph.get("scope").unwrap().is_empty());
    assert_eq!(needs_graph.get("build").unwrap(), &vec!["scope".to_owned()]);

    let test_needs = needs_graph.get("test").unwrap();
    assert_eq!(test_needs.len(), 2);
    assert!(test_needs.contains(&"scope".to_owned()));
    assert!(test_needs.contains(&"build".to_owned()));
}

#[test]
fn workflow_has_job_hashes_annotation() {
    let yaml = r#"
on: push
env:
  CARGO_TERM_COLOR: always
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    let job_hashes: HashMap<String, Vec<u8>> = parsed
        .annotations
        .get(GHA_JOB_HASHES_KEY)
        .expect("gha.job_hashes annotation must exist");

    assert_eq!(job_hashes.len(), 1);
    let hash = job_hashes.get("build").unwrap();
    assert_eq!(hash.len(), 32, "BLAKE3 hash must be 32 bytes");
}

#[test]
fn workflow_job_hashes_differ_for_different_jobs() {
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
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    let job_hashes: HashMap<String, Vec<u8>> = parsed
        .annotations
        .get(GHA_JOB_HASHES_KEY)
        .expect("gha.job_hashes annotation must exist");

    let build_hash = job_hashes.get("build").unwrap();
    let test_hash = job_hashes.get("test").unwrap();
    assert_ne!(
        build_hash, test_hash,
        "different jobs must have different hashes"
    );
}

#[test]
fn workflow_has_job_uses_annotation() {
    let yaml = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
      - uses: ./.github/actions/mise
      - uses: ./.github/actions/build-cli
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    let job_uses: HashMap<String, Vec<String>> = parsed
        .annotations
        .get(GHA_JOB_USES_KEY)
        .expect("gha.job_uses annotation must exist");

    let build_uses = job_uses.get("build").unwrap();
    // Only local uses are included; external (actions/checkout@v6) is excluded.
    assert_eq!(build_uses.len(), 2);
    assert!(build_uses.contains(&".github/actions/mise/action.yml".to_owned()));
    assert!(build_uses.contains(&".github/actions/build-cli/action.yml".to_owned()));
}

#[test]
fn workflow_file_level_imports_include_all_local_uses() {
    let yaml = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: ./.github/actions/mise
      - uses: ./.github/actions/build-cli
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: ./.github/actions/mise
      - uses: ./.github/actions/test-runner
"#;
    let (parsed, interner, _) = parse_workflow(yaml);

    let specifiers: Vec<&str> = parsed
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();

    // Deduplicated: mise appears in both jobs but only once in imports.
    assert_eq!(specifiers.len(), 3);
    assert!(specifiers.contains(&".github/actions/mise/action.yml"));
    assert!(specifiers.contains(&".github/actions/build-cli/action.yml"));
    assert!(specifiers.contains(&".github/actions/test-runner/action.yml"));
}

#[test]
fn workflow_file_level_imports_include_reusable_workflows() {
    let yaml = r#"
on: push
jobs:
  deploy:
    uses: ./.github/workflows/deploy.yml
"#;
    let (parsed, interner, _) = parse_workflow(yaml);

    let specifiers: Vec<&str> = parsed
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();

    assert_eq!(specifiers.len(), 1);
    assert!(specifiers.contains(&".github/workflows/deploy.yml"));
}

#[test]
fn workflow_job_uses_includes_reusable_workflows() {
    let yaml = r#"
on: push
jobs:
  deploy:
    uses: ./.github/workflows/deploy.yml
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: ./.github/actions/mise
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    let job_uses: HashMap<String, Vec<String>> = parsed
        .annotations
        .get(GHA_JOB_USES_KEY)
        .expect("gha.job_uses annotation must exist");

    let deploy_uses = job_uses.get("deploy").unwrap();
    assert_eq!(deploy_uses.len(), 1);
    assert!(deploy_uses.contains(&".github/workflows/deploy.yml".to_owned()));

    let build_uses = job_uses.get("build").unwrap();
    assert_eq!(build_uses.len(), 1);
    assert!(build_uses.contains(&".github/actions/mise/action.yml".to_owned()));
}

#[test]
fn invalid_yaml_produces_empty_result() {
    let yaml = "not: [valid: yaml: {";
    let (parsed, _, _) = parse_workflow(yaml);
    assert!(parsed.virtual_nodes.is_empty());
    assert!(parsed.imports.is_empty());
    assert!(parsed.annotations.is_empty());
}
