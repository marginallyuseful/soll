//! Tests for `JestConfigCollector`.
//!
//! Verifies that the collector:
//! 1. Reports the correct name and metadata.
//! 2. Parses `jest.config.ts` / `jest.config.js` via the `TypeScript` AST context.
//! 3. Parses `jest.config.json` via the `Json` AST context.
//! 4. Stores the result as a `"jest_config"` annotation on `CollectorOutput`.
//! 5. Emits a diagnostic per `SkippedConfigKey`.
//! 6. Returns default output for non-matching AST contexts.
//! 7. Has the correct `file_filter` and `data_file_filter` glob patterns.
//! 8. Is registered in `FactCollectorRegistry::with_defaults()`.
mod common;

use common::collect_for_test;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, Language, RootRelativePath};
use soll_facts::custom::{
    jest_config::JestConfigCollector,
    registry::FactCollectorRegistry,
    traits::{AstContext, AstRequirement, CollectorContext, FactCollector},
};
use soll_jest_config::JestConfig;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn file_id() -> FileId {
    FileId::new(InternId(0))
}

fn rel_path(s: &str) -> RootRelativePath {
    RootRelativePath::from_forward_slash(s)
}

fn parse_ts<'a>(allocator: &'a Allocator, source: &'a str) -> oxc_ast::ast::Program<'a> {
    let ret = Parser::new(allocator, source, SourceType::ts()).parse();
    ret.program
}

fn collect_ts(
    source: &str,
    path_str: &str,
) -> (soll_core::annotations::Annotations, DiagnosticBag) {
    let allocator = Allocator::default();
    let program = parse_ts(&allocator, source);
    let path = rel_path(path_str);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let ctx = CollectorContext {
        ast: AstContext::TypeScript {
            program: &program,
            is_tsx: false,
        },
        source,
        path: &path,
        file_id: file_id(),
        imports: &[],
    };

    let output = collect_for_test(
        &JestConfigCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    (output.annotations, diagnostics)
}

fn collect_json(
    json_str: &str,
    path_str: &str,
) -> (soll_core::annotations::Annotations, DiagnosticBag) {
    let value: serde_json::Value = serde_json::from_str(json_str).unwrap();
    let path = rel_path(path_str);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let ctx = CollectorContext {
        ast: AstContext::Json { value: &value },
        source: json_str,
        path: &path,
        file_id: file_id(),
        imports: &[],
    };

    let output = collect_for_test(
        &JestConfigCollector::new(),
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
fn collector_name_is_jest_config() {
    assert_eq!(JestConfigCollector::new().name(), "JestConfig");
}

#[test]
fn collector_languages_are_js_ts_variants() {
    let collector = JestConfigCollector::new();
    let langs = collector.languages();
    assert!(langs.contains(&Language::TypeScript));
    assert!(langs.contains(&Language::JavaScript));
    assert!(langs.contains(&Language::TypeScriptReact));
    assert!(langs.contains(&Language::JavaScriptReact));
}

#[test]
fn collector_ast_requirement_is_full_ast() {
    assert_eq!(
        JestConfigCollector::new().ast_requirement(),
        AstRequirement::FullAst
    );
}

// ---------------------------------------------------------------------------
// Section 2: file_filter matches jest.config.{ts,js,mjs,cjs}
// ---------------------------------------------------------------------------

#[test]
fn file_filter_matches_jest_config_ts() {
    let collector = JestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("jest.config.ts")));
    assert!(filter.matches(&rel_path("packages/app/jest.config.ts")));
}

#[test]
fn file_filter_matches_jest_config_js() {
    let collector = JestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("jest.config.js")));
}

#[test]
fn file_filter_matches_jest_config_mjs() {
    let collector = JestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("jest.config.mjs")));
}

#[test]
fn file_filter_matches_jest_config_cjs() {
    let collector = JestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("jest.config.cjs")));
}

#[test]
fn file_filter_does_not_match_other_files() {
    let collector = JestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(!filter.matches(&rel_path("src/foo.ts")));
    assert!(!filter.matches(&rel_path("jest.config.json")));
    assert!(!filter.matches(&rel_path("jest.setup.ts")));
}

// ---------------------------------------------------------------------------
// Section 3: data_file_filter matches jest.config.json
// ---------------------------------------------------------------------------

#[test]
fn data_file_filter_matches_jest_config_json() {
    let collector = JestConfigCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(filter.matches(&rel_path("jest.config.json")));
    assert!(filter.matches(&rel_path("packages/web/jest.config.json")));
}

#[test]
fn data_file_filter_does_not_match_non_jest_json() {
    let collector = JestConfigCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(!filter.matches(&rel_path("package.json")));
    assert!(!filter.matches(&rel_path("tsconfig.json")));
    assert!(!filter.matches(&rel_path("jest.config.ts")));
}

// ---------------------------------------------------------------------------
// Section 4: TypeScript/JS AST context — annotation stored
// ---------------------------------------------------------------------------

#[test]
fn ts_config_with_preset_stores_jest_config_annotation() {
    let source = r#"
module.exports = {
  preset: "ts-jest",
};
"#;
    let (annotations, diagnostics) = collect_ts(source, "jest.config.ts");

    assert!(diagnostics.is_empty(), "no skipped keys, no diagnostics");

    let config: Option<JestConfig> = annotations.get(&soll_facts::custom::jest_config::JEST_CONFIG);
    assert!(config.is_some(), "jest_config annotation should be present");

    let config = config.unwrap();
    assert_eq!(config.file_refs.len(), 1);
    assert_eq!(config.file_refs[0].specifier, "ts-jest");
}

#[test]
fn ts_config_empty_object_stores_annotation_with_defaults() {
    let source = "module.exports = {};";
    let (annotations, diagnostics) = collect_ts(source, "jest.config.js");

    assert!(diagnostics.is_empty());

    let config: Option<JestConfig> = annotations.get(&soll_facts::custom::jest_config::JEST_CONFIG);
    assert!(
        config.is_some(),
        "jest_config annotation should be present even for empty config"
    );

    let config = config.unwrap();
    assert!(config.file_refs.is_empty());
    // Default testMatch should be present
    assert!(!config.test_match.is_empty());
}

#[test]
fn ts_config_with_setup_files_stores_annotation() {
    let source = r#"
export default {
  setupFiles: ["./setup.ts", "jest-extended"],
};
"#;
    let (annotations, diagnostics) = collect_ts(source, "jest.config.ts");
    assert!(diagnostics.is_empty());

    let config: Option<JestConfig> = annotations.get(&soll_facts::custom::jest_config::JEST_CONFIG);
    assert!(config.is_some());
    let config = config.unwrap();
    assert_eq!(config.file_refs.len(), 2);
}

// ---------------------------------------------------------------------------
// Section 5: TypeScript/JS — skipped keys emit diagnostics
// ---------------------------------------------------------------------------

#[test]
fn ts_config_dynamic_preset_emits_diagnostic() {
    let source = r#"
module.exports = {
  preset: `${process.env.PRESET}`,
};
"#;
    let (annotations, diagnostics) = collect_ts(source, "jest.config.ts");

    // Annotation should still be stored (with skipped entry recorded)
    let config: Option<JestConfig> = annotations.get(&soll_facts::custom::jest_config::JEST_CONFIG);
    assert!(config.is_some());
    let config = config.unwrap();
    assert_eq!(config.skipped.len(), 1);
    assert_eq!(config.skipped[0].option, "preset");

    // One diagnostic should be emitted for the skipped key
    assert_eq!(
        diagnostics.len(),
        1,
        "one diagnostic per skipped key expected"
    );
}

#[test]
fn ts_config_multiple_skipped_keys_emit_multiple_diagnostics() {
    let source = r#"
module.exports = {
  preset: process.env.PRESET,
  resolver: process.env.RESOLVER,
};
"#;
    let (annotations, diagnostics) = collect_ts(source, "jest.config.ts");

    let config: Option<JestConfig> = annotations.get(&soll_facts::custom::jest_config::JEST_CONFIG);
    assert!(config.is_some());
    assert_eq!(config.unwrap().skipped.len(), 2);
    assert_eq!(diagnostics.len(), 2, "two diagnostics for two skipped keys");
}

#[test]
fn diagnostic_message_contains_option_name() {
    let source = r#"
module.exports = {
  preset: process.env.X,
};
"#;
    let (_, diagnostics) = collect_ts(source, "jest.config.ts");

    assert_eq!(diagnostics.len(), 1);
    let diag = &diagnostics.diagnostics()[0];
    assert!(
        diag.message.contains("preset"),
        "diagnostic message should mention the config key: {}",
        diag.message
    );
}

// ---------------------------------------------------------------------------
// Section 6: JSON AST context — annotation stored
// ---------------------------------------------------------------------------

#[test]
fn json_config_stores_jest_config_annotation() {
    let json = r#"{"preset": "ts-jest"}"#;
    let (annotations, diagnostics) = collect_json(json, "jest.config.json");

    assert!(diagnostics.is_empty());

    let config: Option<JestConfig> = annotations.get(&soll_facts::custom::jest_config::JEST_CONFIG);
    assert!(config.is_some(), "jest_config annotation should be present");
    let config = config.unwrap();
    assert_eq!(config.file_refs.len(), 1);
    assert_eq!(config.file_refs[0].specifier, "ts-jest");
}

#[test]
fn json_config_empty_object_stores_annotation_with_defaults() {
    let json = r#"{}"#;
    let (annotations, diagnostics) = collect_json(json, "jest.config.json");

    assert!(diagnostics.is_empty());
    let config: Option<JestConfig> = annotations.get(&soll_facts::custom::jest_config::JEST_CONFIG);
    assert!(config.is_some());
    assert!(!config.unwrap().test_match.is_empty());
}

#[test]
fn json_config_with_multiple_refs_stores_all() {
    let json = r#"{
  "preset": "ts-jest",
  "testEnvironment": "node",
  "setupFiles": ["./setup.ts"]
}"#;
    let (annotations, diagnostics) = collect_json(json, "jest.config.json");

    assert!(diagnostics.is_empty());
    let config: Option<JestConfig> = annotations.get(&soll_facts::custom::jest_config::JEST_CONFIG);
    assert!(config.is_some());
    let config = config.unwrap();
    // preset + testEnvironment (mapped to jest-environment-node) + setupFiles entry
    assert_eq!(config.file_refs.len(), 3);
}

// ---------------------------------------------------------------------------
// Section 7: Non-matching AST context returns empty output
// ---------------------------------------------------------------------------

#[test]
fn kotlin_ast_context_returns_empty_output() {
    let path = rel_path("src/Foo.kt");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    // We need a tree-sitter tree for the Kotlin variant; create a minimal one.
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
        &JestConfigCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    assert!(output.annotations.is_empty());
    assert!(output.import_actions.is_empty());
    assert!(diagnostics.is_empty());
}

// ---------------------------------------------------------------------------
// Section 8: Registry integration
// ---------------------------------------------------------------------------

#[test]
fn with_defaults_includes_jest_config_collector() {
    let registry = FactCollectorRegistry::new().with_defaults();
    let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
    assert!(
        names.contains(&"JestConfig"),
        "with_defaults() should register JestConfigCollector; found: {:?}",
        names
    );
}

#[test]
fn registry_with_defaults_has_seventeen_collectors() {
    let registry = FactCollectorRegistry::new().with_defaults();
    assert_eq!(
        registry.collectors().len(),
        17,
        "with_defaults() should register 17 collectors"
    );
}

#[test]
fn registry_needs_data_file_parse_for_jest_config_json() {
    let registry = FactCollectorRegistry::new().with_defaults();
    assert!(
        registry.needs_data_file_parse(&rel_path("jest.config.json")),
        "defaults registry should need data file parse for jest.config.json"
    );
    assert!(
        !registry.needs_data_file_parse(&rel_path("package.json")),
        "defaults registry should not need data file parse for package.json"
    );
}
