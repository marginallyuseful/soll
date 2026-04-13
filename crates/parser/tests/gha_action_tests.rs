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
    let (parsed, interner, _) = parse_action(yaml);
    assert!(
        parsed.virtual_nodes.is_empty(),
        "action files produce no virtual nodes"
    );
    assert_eq!(parsed.imports.len(), 2);

    let specifiers: Vec<&str> = parsed
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(specifiers.contains(&".github/actions/mise/action.yml"));
    assert!(specifiers.contains(&".github/actions/upload-artifact/action.yml"));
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
  using: node24
  main: dist/index.js
"#;
    let (parsed, _, _) = parse_action(yaml);
    assert!(parsed.imports.is_empty());
}
