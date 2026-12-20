//! Tests for `BunConfigCollector`.
//!
//! Verifies that the collector:
//! 1. Reports the correct name and metadata.
//! 2. Parses `bunfig.toml` TOML content via the `Json` AST context (pipeline
//!    converts TOML to JSON before calling collectors).
//! 3. Stores the result as a `"bun_config"` annotation on `CollectorOutput`.
//! 4. Returns default output for non-matching AST contexts.
//! 5. Has the correct `data_file_filter` glob patterns.
//! 6. Has `None` for `file_filter` and empty `languages`.
mod common;

use common::collect_for_test;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::{
    bun_config::{BunConfigCollector, BunTestConfig},
    traits::{AstContext, AstRequirement, CollectorContext, FactCollector},
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn file_id() -> FileId {
    FileId::new(InternId(0))
}

fn rel_path(s: &str) -> RootRelativePath {
    RootRelativePath::from_forward_slash(s)
}

/// Simulates the pipeline's TOML-to-JSON conversion: parses TOML content into
/// a `serde_json::Value` and calls the collector with `AstContext::Json`.
fn collect_toml(
    toml_source: &str,
    path_str: &str,
) -> (soll_core::annotations::Annotations, DiagnosticBag) {
    // Mirror the pipeline: parse TOML, convert to serde_json::Value.
    let toml_val: toml::Value = toml::from_str(toml_source).expect("test TOML must be valid");
    let json_value = serde_json::to_value(toml_val).expect("TOML-to-JSON conversion must succeed");

    let path = rel_path(path_str);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let ctx = CollectorContext {
        ast: AstContext::Json { value: &json_value },
        source: toml_source,
        path: &path,
        file_id: file_id(),
        imports: &[],
    };

    let output = collect_for_test(
        &BunConfigCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    (output.annotations, diagnostics)
}

// ---------------------------------------------------------------------------
// Section 1: Trait metadata
// ---------------------------------------------------------------------------

#[test]
fn collector_name_is_bun_config() {
    assert_eq!(BunConfigCollector::new().name(), "BunConfig");
}

#[test]
fn collector_languages_is_empty() {
    let collector = BunConfigCollector::new();
    assert!(
        collector.languages().is_empty(),
        "TOML is data-only, languages should be empty"
    );
}

#[test]
fn collector_ast_requirement_is_none() {
    assert_eq!(
        BunConfigCollector::new().ast_requirement(),
        AstRequirement::None
    );
}

#[test]
fn collector_file_filter_is_none() {
    assert!(
        BunConfigCollector::new().file_filter().is_none(),
        "BunConfigCollector should not have a source file filter"
    );
}

// ---------------------------------------------------------------------------
// Section 2: data_file_filter matches bunfig.toml
// ---------------------------------------------------------------------------

#[test]
fn data_file_filter_matches_bunfig_toml() {
    let collector = BunConfigCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(filter.matches(&rel_path("bunfig.toml")));
    assert!(filter.matches(&rel_path("packages/app/bunfig.toml")));
}

#[test]
fn data_file_filter_does_not_match_non_bunfig() {
    let collector = BunConfigCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(!filter.matches(&rel_path("package.json")));
    assert!(!filter.matches(&rel_path("Cargo.toml")));
    assert!(!filter.matches(&rel_path("jest.config.json")));
}

// ---------------------------------------------------------------------------
// Section 3: TOML with [test] section — annotation stored
// ---------------------------------------------------------------------------

#[test]
fn toml_with_preload_stores_bun_config_annotation() {
    let toml = r#"
[test]
preload = ["./setup.ts"]
"#;
    let (annotations, diagnostics) = collect_toml(toml, "bunfig.toml");

    assert!(diagnostics.is_empty(), "no diagnostics expected");

    let config: Option<BunTestConfig> =
        annotations.get(&soll_facts::custom::bun_config::BUN_CONFIG);
    assert!(config.is_some(), "bun_config annotation should be present");

    let config = config.unwrap();
    assert_eq!(config.preload, vec!["./setup.ts"]);
    assert!(config.root.is_none());
    assert!(config.path_ignore_patterns.is_empty());
}

#[test]
fn toml_with_root_stores_annotation() {
    let toml = r#"
[test]
root = "src"
"#;
    let (annotations, diagnostics) = collect_toml(toml, "bunfig.toml");
    assert!(diagnostics.is_empty());

    let config: Option<BunTestConfig> =
        annotations.get(&soll_facts::custom::bun_config::BUN_CONFIG);
    assert!(config.is_some());
    let config = config.unwrap();
    assert_eq!(config.root, Some("src".to_owned()));
}

#[test]
fn toml_with_path_ignore_patterns_stores_annotation() {
    let toml = r#"
[test]
pathIgnorePatterns = ["node_modules", "dist"]
"#;
    let (annotations, diagnostics) = collect_toml(toml, "bunfig.toml");
    assert!(diagnostics.is_empty());

    let config: Option<BunTestConfig> =
        annotations.get(&soll_facts::custom::bun_config::BUN_CONFIG);
    assert!(config.is_some());
    let config = config.unwrap();
    assert_eq!(config.path_ignore_patterns, vec!["node_modules", "dist"]);
}

#[test]
fn toml_with_all_test_fields_stores_annotation() {
    let toml = r#"
[test]
preload = ["./setup.ts", "./env.ts"]
root = "tests"
pathIgnorePatterns = ["fixtures"]
"#;
    let (annotations, diagnostics) = collect_toml(toml, "packages/app/bunfig.toml");
    assert!(diagnostics.is_empty());

    let config: Option<BunTestConfig> =
        annotations.get(&soll_facts::custom::bun_config::BUN_CONFIG);
    assert!(config.is_some());
    let config = config.unwrap();
    assert_eq!(config.preload, vec!["./setup.ts", "./env.ts"]);
    assert_eq!(config.root, Some("tests".to_owned()));
    assert_eq!(config.path_ignore_patterns, vec!["fixtures"]);
}

// ---------------------------------------------------------------------------
// Section 4: TOML without [test] section — default annotation
// ---------------------------------------------------------------------------

#[test]
fn toml_without_test_section_stores_default_annotation() {
    let toml = r#"
[install]
peer = true
"#;
    let (annotations, diagnostics) = collect_toml(toml, "bunfig.toml");
    assert!(diagnostics.is_empty());

    let config: Option<BunTestConfig> =
        annotations.get(&soll_facts::custom::bun_config::BUN_CONFIG);
    assert!(
        config.is_some(),
        "bun_config annotation should be present even without [test] section"
    );
    let config = config.unwrap();
    assert!(config.preload.is_empty());
    assert!(config.root.is_none());
    assert!(config.path_ignore_patterns.is_empty());
}

#[test]
fn empty_toml_stores_default_annotation() {
    let toml = "";
    let (annotations, diagnostics) = collect_toml(toml, "bunfig.toml");
    assert!(diagnostics.is_empty());

    let config: Option<BunTestConfig> =
        annotations.get(&soll_facts::custom::bun_config::BUN_CONFIG);
    assert!(config.is_some());
    let config = config.unwrap();
    assert!(config.preload.is_empty());
    assert!(config.root.is_none());
    assert!(config.path_ignore_patterns.is_empty());
}

// ---------------------------------------------------------------------------
// Section 5: Non-matching AST context returns empty output
// ---------------------------------------------------------------------------

#[test]
fn kotlin_ast_context_returns_empty_output() {
    let path = rel_path("src/Foo.kt");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_kotlin_ng::LANGUAGE.into())
        .expect("Kotlin grammar must load");
    let tree = parser.parse("fun main() {}", None).unwrap();

    let ctx = CollectorContext {
        ast: AstContext::Kotlin { tree: &tree },
        source: "fun main() {}",
        path: &path,
        file_id: file_id(),
        imports: &[],
    };

    let output = collect_for_test(
        &BunConfigCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    assert!(output.annotations.is_empty());
    assert!(output.import_actions.is_empty());
    assert!(diagnostics.is_empty());
}

// ---------------------------------------------------------------------------
// Section 6: BunTestConfig serde round-trip
// ---------------------------------------------------------------------------

#[test]
fn bun_test_config_default_is_empty() {
    let config = BunTestConfig::default();
    assert!(config.preload.is_empty());
    assert!(config.root.is_none());
    assert!(config.path_ignore_patterns.is_empty());
}

#[test]
fn bun_test_config_serde_round_trip() {
    let config = BunTestConfig {
        preload: vec!["./setup.ts".to_owned()],
        root: Some("src".to_owned()),
        path_ignore_patterns: vec!["node_modules".to_owned()],
    };
    let json = soll_core::json::to_string(&config).unwrap();
    let deserialized: BunTestConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(deserialized.preload, config.preload);
    assert_eq!(deserialized.root, config.root);
    assert_eq!(
        deserialized.path_ignore_patterns,
        config.path_ignore_patterns
    );
}
