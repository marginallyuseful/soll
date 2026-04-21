//! Tests for `WranglerConfigCollector`.
//!
//! Verifies that the collector:
//! 1. Reports the correct name and metadata.
//! 2. Parses `wrangler.toml` TOML content via the `Json` AST context (pipeline
//!    converts TOML to JSON before calling collectors).
//! 3. Stores the result as a `"wrangler_config"` annotation on `CollectorOutput`.
//! 4. Returns default output for non-matching AST contexts.
//! 5. Has the correct `data_file_filter` glob patterns.
//! 6. Has `None` for `file_filter` and empty `languages`.
//! 7. Emits `WranglerMainMissing` diagnostic when `main` is absent.

use soll_core::{DiagnosticBag, ErrorCode, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::{
    traits::{AstContext, AstRequirement, CollectorContext, FactCollector},
    wrangler_config::{ServiceBinding, WranglerConfig, WranglerConfigCollector},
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

    let output = WranglerConfigCollector::new().collect(&ctx, &mut interner, &mut diagnostics);
    (output.annotations, diagnostics)
}

/// Simulates calling the collector with pre-parsed JSON (e.g. from a JSONC file
/// after comment stripping).
fn collect_json(
    json_source: &str,
    path_str: &str,
) -> (soll_core::annotations::Annotations, DiagnosticBag) {
    let json_value: serde_json::Value =
        serde_json::from_str(json_source).expect("test JSON must be valid");

    let path = rel_path(path_str);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let ctx = CollectorContext {
        ast: AstContext::Json { value: &json_value },
        source: json_source,
        path: &path,
        file_id: file_id(),
        imports: &[],
    };

    let output = WranglerConfigCollector::new().collect(&ctx, &mut interner, &mut diagnostics);
    (output.annotations, diagnostics)
}

// ---------------------------------------------------------------------------
// Section 1: Trait metadata
// ---------------------------------------------------------------------------

#[test]
fn collector_name_is_wrangler_config() {
    assert_eq!(WranglerConfigCollector::new().name(), "WranglerConfig");
}

#[test]
fn collector_languages_is_empty() {
    let collector = WranglerConfigCollector::new();
    assert!(
        collector.languages().is_empty(),
        "wrangler config is data-only, languages should be empty"
    );
}

#[test]
fn collector_ast_requirement_is_none() {
    assert_eq!(
        WranglerConfigCollector::new().ast_requirement(),
        AstRequirement::None
    );
}

#[test]
fn collector_file_filter_is_none() {
    assert!(
        WranglerConfigCollector::new().file_filter().is_none(),
        "WranglerConfigCollector should not have a source file filter"
    );
}

// ---------------------------------------------------------------------------
// Section 2: data_file_filter matches wrangler.toml and wrangler.jsonc
// ---------------------------------------------------------------------------

#[test]
fn data_file_filter_matches_wrangler_toml() {
    let collector = WranglerConfigCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(filter.matches(&rel_path("wrangler.toml")));
    assert!(filter.matches(&rel_path("packages/api/wrangler.toml")));
}

#[test]
fn data_file_filter_matches_wrangler_jsonc() {
    let collector = WranglerConfigCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(filter.matches(&rel_path("wrangler.jsonc")));
    assert!(filter.matches(&rel_path("packages/api/wrangler.jsonc")));
}

#[test]
fn data_file_filter_does_not_match_non_wrangler() {
    let collector = WranglerConfigCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(!filter.matches(&rel_path("package.json")));
    assert!(!filter.matches(&rel_path("Cargo.toml")));
    assert!(!filter.matches(&rel_path("bunfig.toml")));
    assert!(!filter.matches(&rel_path("wrangler.json")));
}

// ---------------------------------------------------------------------------
// Section 3: TOML with all fields (main, name, services)
// ---------------------------------------------------------------------------

#[test]
fn toml_with_all_fields_stores_wrangler_config_annotation() {
    let toml = r#"
name = "my-worker"
main = "src/index.ts"

[[services]]
binding = "AUTH"
service = "auth-worker"

[[services]]
binding = "STORAGE"
service = "storage-worker"
"#;
    let (annotations, diagnostics) = collect_toml(toml, "wrangler.toml");

    assert!(diagnostics.is_empty(), "no diagnostics expected");

    let config: Option<WranglerConfig> = annotations.get("wrangler_config");
    assert!(
        config.is_some(),
        "wrangler_config annotation should be present"
    );

    let config = config.unwrap();
    assert_eq!(config.main, Some("src/index.ts".to_owned()));
    assert_eq!(config.name, Some("my-worker".to_owned()));
    assert_eq!(config.services.len(), 2);
    assert_eq!(config.services[0].binding, "AUTH");
    assert_eq!(config.services[0].service, "auth-worker");
    assert_eq!(config.services[1].binding, "STORAGE");
    assert_eq!(config.services[1].service, "storage-worker");
}

// ---------------------------------------------------------------------------
// Section 4: TOML with only main — name=None, empty services
// ---------------------------------------------------------------------------

#[test]
fn toml_with_only_main_stores_annotation() {
    let toml = r#"
main = "src/worker.ts"
"#;
    let (annotations, diagnostics) = collect_toml(toml, "wrangler.toml");
    assert!(diagnostics.is_empty());

    let config: Option<WranglerConfig> = annotations.get("wrangler_config");
    assert!(config.is_some());
    let config = config.unwrap();
    assert_eq!(config.main, Some("src/worker.ts".to_owned()));
    assert!(config.name.is_none());
    assert!(config.services.is_empty());
}

// ---------------------------------------------------------------------------
// Section 5: TOML without main — WranglerMainMissing diagnostic
// ---------------------------------------------------------------------------

#[test]
fn toml_without_main_emits_wrangler_main_missing_diagnostic() {
    let toml = r#"
name = "my-worker"
"#;
    let (annotations, diagnostics) = collect_toml(toml, "wrangler.toml");

    // The WranglerMainMissing diagnostic should be emitted.
    assert_eq!(diagnostics.len(), 1, "expected exactly one diagnostic");
    let diag = &diagnostics.diagnostics()[0];
    assert_eq!(diag.code, ErrorCode::WranglerMainMissing);

    // The annotation should still be present with main=None.
    let config: Option<WranglerConfig> = annotations.get("wrangler_config");
    assert!(config.is_some());
    let config = config.unwrap();
    assert!(config.main.is_none());
    assert_eq!(config.name, Some("my-worker".to_owned()));
}

// ---------------------------------------------------------------------------
// Section 6: TOML with services array
// ---------------------------------------------------------------------------

#[test]
fn toml_with_services_extracts_service_bindings() {
    let toml = r#"
main = "src/index.ts"

[[services]]
binding = "API"
service = "api-worker"
"#;
    let (annotations, diagnostics) = collect_toml(toml, "wrangler.toml");
    assert!(diagnostics.is_empty());

    let config: Option<WranglerConfig> = annotations.get("wrangler_config");
    let config = config.unwrap();
    assert_eq!(config.services.len(), 1);
    assert_eq!(config.services[0].binding, "API");
    assert_eq!(config.services[0].service, "api-worker");
}

// ---------------------------------------------------------------------------
// Section 7: TOML with empty services
// ---------------------------------------------------------------------------

#[test]
fn toml_with_no_services_key_has_empty_vec() {
    let toml = r#"
main = "src/index.ts"
name = "worker"
"#;
    let (annotations, diagnostics) = collect_toml(toml, "wrangler.toml");
    assert!(diagnostics.is_empty());

    let config: Option<WranglerConfig> = annotations.get("wrangler_config");
    let config = config.unwrap();
    assert!(config.services.is_empty());
}

// ---------------------------------------------------------------------------
// Section 8: Non-JSON AST context returns default CollectorOutput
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

    let output = WranglerConfigCollector::new().collect(&ctx, &mut interner, &mut diagnostics);
    assert!(output.annotations.is_empty());
    assert!(output.import_actions.is_empty());
    assert!(diagnostics.is_empty());
}

// ---------------------------------------------------------------------------
// Section 9: Realistic wrangler.toml example
// ---------------------------------------------------------------------------

#[test]
fn realistic_wrangler_toml_extracts_correctly() {
    let toml = r#"
name = "my-api"
main = "src/index.ts"
compatibility_date = "2024-01-01"

[vars]
ENVIRONMENT = "production"

[[services]]
binding = "AUTH"
service = "auth-service"

[[services]]
binding = "QUEUE"
service = "queue-processor"
"#;
    let (annotations, diagnostics) = collect_toml(toml, "packages/api/wrangler.toml");
    assert!(diagnostics.is_empty());

    let config: Option<WranglerConfig> = annotations.get("wrangler_config");
    let config = config.unwrap();
    assert_eq!(config.name, Some("my-api".to_owned()));
    assert_eq!(config.main, Some("src/index.ts".to_owned()));
    assert_eq!(config.services.len(), 2);
    assert_eq!(config.services[0].binding, "AUTH");
    assert_eq!(config.services[0].service, "auth-service");
    assert_eq!(config.services[1].binding, "QUEUE");
    assert_eq!(config.services[1].service, "queue-processor");
}

// ---------------------------------------------------------------------------
// Section 10: JSONC path — JSON parsed from wrangler.jsonc
// ---------------------------------------------------------------------------

#[test]
fn jsonc_with_all_fields_stores_wrangler_config_annotation() {
    let json = r#"{
        "name": "jsonc-worker",
        "main": "src/index.ts",
        "services": [
            { "binding": "DB", "service": "db-worker" }
        ]
    }"#;
    let (annotations, diagnostics) = collect_json(json, "wrangler.jsonc");
    assert!(diagnostics.is_empty());

    let config: Option<WranglerConfig> = annotations.get("wrangler_config");
    let config = config.unwrap();
    assert_eq!(config.main, Some("src/index.ts".to_owned()));
    assert_eq!(config.name, Some("jsonc-worker".to_owned()));
    assert_eq!(config.services.len(), 1);
    assert_eq!(config.services[0].binding, "DB");
    assert_eq!(config.services[0].service, "db-worker");
}

// ---------------------------------------------------------------------------
// Section 11: WranglerConfig serde round-trip
// ---------------------------------------------------------------------------

#[test]
fn wrangler_config_default_is_empty() {
    let config = WranglerConfig::default();
    assert!(config.main.is_none());
    assert!(config.name.is_none());
    assert!(config.services.is_empty());
}

#[test]
fn wrangler_config_serde_round_trip() {
    let config = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("my-worker".to_owned()),
        services: vec![ServiceBinding {
            binding: "AUTH".to_owned(),
            service: "auth-worker".to_owned(),
        }],
    };
    let json = serde_json::to_string(&config).unwrap();
    let deserialized: WranglerConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(deserialized.main, config.main);
    assert_eq!(deserialized.name, config.name);
    assert_eq!(deserialized.services.len(), 1);
    assert_eq!(deserialized.services[0].binding, "AUTH");
    assert_eq!(deserialized.services[0].service, "auth-worker");
}
