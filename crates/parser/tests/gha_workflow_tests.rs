//! Tests for GitHubActionsParser — workflow file parsing into virtual job nodes.

use soll_core::gha::{GhaJobInfo, GHA_JOB_KEY};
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
fn workflow_produces_virtual_node_per_job() {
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
        parsed.imports.is_empty(),
        "workflow file-level imports must be empty"
    );
    assert_eq!(parsed.virtual_nodes.len(), 2);

    let paths: Vec<&str> = parsed
        .virtual_nodes
        .iter()
        .map(|n| n.path.as_str())
        .collect();
    assert!(paths.contains(&".github/workflows/ci.yml#build"));
    assert!(paths.contains(&".github/workflows/ci.yml#test"));
}

#[test]
fn virtual_node_has_gha_job_annotation() {
    let yaml = r#"
on: push
jobs:
  deploy:
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    assert_eq!(parsed.virtual_nodes.len(), 1);

    let node = &parsed.virtual_nodes[0];
    let info: GhaJobInfo = node
        .annotations
        .get(GHA_JOB_KEY)
        .expect("gha.job annotation must exist");
    assert_eq!(info.job_key, "deploy");
    assert_eq!(info.workflow, ".github/workflows/ci.yml");
}

#[test]
fn virtual_node_extracts_local_uses_imports() {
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
    let (parsed, interner, _) = parse_workflow(yaml);
    let node = &parsed.virtual_nodes[0];
    assert_eq!(node.imports.len(), 2, "only local uses should be imports");

    let specifiers: Vec<&str> = node
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(specifiers.contains(&".github/actions/mise/action.yml"));
    assert!(specifiers.contains(&".github/actions/build-cli/action.yml"));
}

#[test]
fn virtual_node_extracts_needs_as_imports() {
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
    let (parsed, interner, _) = parse_workflow(yaml);
    assert_eq!(parsed.virtual_nodes.len(), 3);

    let build_node = parsed
        .virtual_nodes
        .iter()
        .find(|n| n.path.ends_with("#build"))
        .unwrap();
    let build_specifiers: Vec<&str> = build_node
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(build_specifiers.contains(&".github/workflows/ci.yml#scope"));

    let test_node = parsed
        .virtual_nodes
        .iter()
        .find(|n| n.path.ends_with("#test"))
        .unwrap();
    assert_eq!(test_node.imports.len(), 2);
    let test_specifiers: Vec<&str> = test_node
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(test_specifiers.contains(&".github/workflows/ci.yml#scope"));
    assert!(test_specifiers.contains(&".github/workflows/ci.yml#build"));
}

#[test]
fn virtual_node_extracts_reusable_workflow_call() {
    let yaml = r#"
on: push
jobs:
  deploy:
    uses: ./.github/workflows/deploy.yml
"#;
    let (parsed, interner, _) = parse_workflow(yaml);
    let node = &parsed.virtual_nodes[0];

    let specifiers: Vec<&str> = node
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(specifiers.contains(&".github/workflows/deploy.yml"));
}

#[test]
fn content_hash_input_is_populated() {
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
    let node = &parsed.virtual_nodes[0];
    assert!(
        !node.content_hash_input.is_empty(),
        "content hash input must be populated"
    );
}

#[test]
fn invalid_yaml_produces_empty_result() {
    let yaml = "not: [valid: yaml: {";
    let (parsed, _, _) = parse_workflow(yaml);
    assert!(parsed.virtual_nodes.is_empty());
    assert!(parsed.imports.is_empty());
}
