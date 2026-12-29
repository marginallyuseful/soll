//! Tests for GitHubActionsParser — composite action file parsing.

use soll_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::GitHubActionsParser;

fn parse_action(source: &str) -> (soll_parser::ParsedFile, Interner, DiagnosticBag) {
    let parser = GitHubActionsParser::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new(".github/actions/build-cli/action.yml");
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

#[test]
fn handles_gha_language() {
    let parser = GitHubActionsParser::new();
    assert_eq!(parser.languages(), &[Language::GitHubActions]);
}

#[test]
fn is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<GitHubActionsParser>();
}

#[test]
fn implements_debug() {
    let parser = GitHubActionsParser::new();
    let debug = format!("{:?}", parser);
    assert!(debug.contains("GitHubActionsParser"));
}

#[test]
fn composite_action_extracts_local_uses() {
    let yaml = r#"
name: "Build CLI"
runs:
  using: composite
  steps:
    - uses: ./.github/actions/mise
      with:
        install_args: "rust"
    - run: cargo build
    - uses: ./.github/actions/upload-artifact
"#;
    let (parsed, interner, diagnostics) = parse_action(yaml);
    let specifiers: Vec<&str> = parsed
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    let uses: Vec<&str> = specifiers
        .iter()
        .copied()
        .filter(|specifier| specifier.ends_with("/action.yml"))
        .collect();
    assert_eq!(uses.len(), 2);
    assert!(specifiers.contains(&".github/actions/mise/action.yml"));
    assert!(specifiers.contains(&".github/actions/upload-artifact/action.yml"));
    assert!(diagnostics.is_empty());
}

#[test]
fn composite_action_external_uses_not_imported() {
    let yaml = r#"
name: "Checkout"
runs:
  using: composite
  steps:
    - uses: actions/checkout@v6
    - uses: ./.github/actions/mise
"#;
    let (parsed, interner, _) = parse_action(yaml);
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        ".github/actions/mise/action.yml"
    );
}

#[test]
fn composite_action_no_steps_produces_empty_imports() {
    let yaml = r#"
name: "Simple"
runs:
  using: composite
  steps: []
"#;
    let (parsed, _, _) = parse_action(yaml);
    assert!(parsed.imports.is_empty());
}

#[test]
fn js_action_produces_import_for_runs_main() {
    // action at .github/actions/build-cli/action.yml with runs.using: node20
    // should produce import to ".github/actions/build-cli/dist/index.js"
    let yaml = r#"
name: "Build CLI"
runs:
  using: node20
  main: dist/index.js
"#;
    let (parsed, interner, _) = parse_action(yaml);
    assert_eq!(
        parsed.imports.len(),
        1,
        "JS action should produce one import"
    );
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        ".github/actions/build-cli/dist/index.js",
    );
}

#[test]
fn js_action_with_node16_produces_import() {
    // older node version still works
    let yaml = r#"
name: "My Action"
runs:
  using: node16
  main: index.js
"#;
    let (parsed, interner, _) = parse_action(yaml);
    assert_eq!(
        parsed.imports.len(),
        1,
        "node16 action should produce one import"
    );
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        ".github/actions/build-cli/index.js",
    );
}

#[test]
fn composite_action_does_not_produce_runs_main_import() {
    // runs.using: composite should NOT produce a runs.main import
    let yaml = r#"
name: "Composite Action"
runs:
  using: composite
  steps:
    - uses: ./.github/actions/mise
"#;
    let (parsed, interner, _) = parse_action(yaml);
    let specifiers: Vec<&str> = parsed
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    // Should only have the step uses import, not any runs.main import
    assert_eq!(parsed.imports.len(), 1);
    assert!(specifiers.contains(&".github/actions/mise/action.yml"));
}
