//! Tests for the data_file_filter mechanism and JSON data file extraction.
//!
//! Verifies that:
//! 1. `FactCollector::data_file_filter()` returns `None` by default.
//! 2. Collectors can override `data_file_filter()` to match JSON files.
//! 3. `FactCollectorRegistry::needs_data_file_parse()` returns true when
//!    any registered collector's `data_file_filter` matches the path.
//! 4. `AstContext::Json` variant carries a parsed `serde_json::Value`.
//! 5. `extract_file_fact` runs matching collectors on JSON data files
//!    and stores their annotations in the `FileFact`.
//! 6. JSON files with no matching data_file_filter still return `None`
//!    (backwards-compatible behaviour).

use soll_core::{
    category::{FileCategory, Language},
    DiagnosticBag, FileId, Interner, MemoryFs, RootRelativePath,
};
use soll_facts::custom::{
    registry::FactCollectorRegistry,
    traits::{
        AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
    },
};
use std::path::Path;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn rel_path(s: &str) -> RootRelativePath {
    RootRelativePath::from_forward_slash(s)
}

fn make_file_id(path: &str, interner: &mut Interner) -> FileId {
    FileId::new(interner.intern(path))
}

// ---------------------------------------------------------------------------
// A test collector that uses data_file_filter to match JSON files
// ---------------------------------------------------------------------------

/// Collector that only processes JSON files matching a glob pattern.
/// Records whether it was called and what JSON value was seen.
#[derive(Debug)]
struct JsonDataCollector {
    filter: FileFilter,
    annotation_key: &'static str,
}

impl JsonDataCollector {
    fn new(pattern: &str, annotation_key: &'static str) -> Self {
        Self {
            filter: FileFilter::Glob(vec![pattern.to_owned()]),
            annotation_key,
        }
    }
}

impl FactCollector for JsonDataCollector {
    fn name(&self) -> &str {
        "JsonData"
    }

    /// This collector has no source language — it only operates on data files.
    fn languages(&self) -> &[Language] {
        &[]
    }

    fn ast_requirement(&self) -> AstRequirement {
        // Data-file collectors don't need a source AST.
        AstRequirement::None
    }

    fn data_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.filter)
    }

    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let mut output = CollectorOutput::default();

        if let AstContext::Json { value } = &ctx.ast {
            // Record the raw JSON as a string annotation to prove we saw the value.
            let serialized = serde_json::to_string(value).unwrap_or_default();
            output.annotations.set(self.annotation_key, &serialized);
        }

        output
    }
}

// ---------------------------------------------------------------------------
// A minimal source collector (no data_file_filter) for comparison
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct SourceOnlyCollector;

impl FactCollector for SourceOnlyCollector {
    fn name(&self) -> &str {
        "SourceOnly"
    }

    fn languages(&self) -> &[Language] {
        &[Language::TypeScript]
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn collect(
        &self,
        _ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        CollectorOutput::default()
    }
}

// ---------------------------------------------------------------------------
// Section 1: data_file_filter() default behaviour
// ---------------------------------------------------------------------------

#[test]
fn source_only_collector_has_no_data_file_filter() {
    let collector = SourceOnlyCollector;
    assert!(
        collector.data_file_filter().is_none(),
        "default data_file_filter() should return None"
    );
}

#[test]
fn json_data_collector_returns_data_file_filter() {
    let collector = JsonDataCollector::new("**/*.json", "json.content");
    assert!(
        collector.data_file_filter().is_some(),
        "JsonDataCollector should return Some from data_file_filter()"
    );
}

// ---------------------------------------------------------------------------
// Section 2: AstContext::Json variant
// ---------------------------------------------------------------------------

#[test]
fn ast_context_json_variant_carries_value() {
    let json_str = r#"{"name":"test","version":"1.0.0"}"#;
    let value: serde_json::Value = serde_json::from_str(json_str).unwrap();

    // Verify the variant can be constructed and matched.
    let ast: AstContext<'_> = AstContext::Json { value: &value };
    match ast {
        AstContext::Json { value } => {
            assert_eq!(value["name"], serde_json::Value::String("test".to_owned()));
        }
        _ => panic!("expected AstContext::Json"),
    }
}

// ---------------------------------------------------------------------------
// Section 3: FactCollectorRegistry::needs_data_file_parse()
// ---------------------------------------------------------------------------

#[test]
fn empty_registry_does_not_need_data_file_parse() {
    let registry = FactCollectorRegistry::new();
    assert!(
        !registry.needs_data_file_parse(&rel_path("package.json")),
        "empty registry should never need data file parse"
    );
}

#[test]
fn registry_with_source_only_collector_does_not_need_data_file_parse() {
    let registry = FactCollectorRegistry::new().add(SourceOnlyCollector);
    assert!(
        !registry.needs_data_file_parse(&rel_path("package.json")),
        "a source-only collector should not trigger data file parsing"
    );
}

#[test]
fn registry_with_matching_data_collector_needs_parse() {
    let registry =
        FactCollectorRegistry::new().add(JsonDataCollector::new("**/package.json", "test"));
    assert!(
        registry.needs_data_file_parse(&rel_path("package.json")),
        "should need data file parse when a collector's data_file_filter matches"
    );
}

#[test]
fn registry_with_non_matching_data_collector_does_not_need_parse() {
    let registry =
        FactCollectorRegistry::new().add(JsonDataCollector::new("**/jest.config.json", "test"));
    assert!(
        !registry.needs_data_file_parse(&rel_path("package.json")),
        "should not need data file parse when filter does not match the path"
    );
}

#[test]
fn registry_needs_parse_when_any_collector_matches() {
    // One collector matches jest.config.json, another matches package.json.
    let registry = FactCollectorRegistry::new()
        .add(JsonDataCollector::new("**/jest.config.json", "jest"))
        .add(JsonDataCollector::new("**/package.json", "pkg"));

    assert!(registry.needs_data_file_parse(&rel_path("jest.config.json")));
    assert!(registry.needs_data_file_parse(&rel_path("package.json")));
    assert!(!registry.needs_data_file_parse(&rel_path("tsconfig.json")));
}

// ---------------------------------------------------------------------------
// Section 4: extract_file_fact for JSON files with matching collectors
// ---------------------------------------------------------------------------

#[test]
fn extract_json_without_matching_collector_returns_none() {
    // This is the backwards-compatible case: no data_file_filter registered.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/package.json");
    fs.add_file("/project/package.json", r#"{"name":"test"}"#);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/package.json", &mut interner);
    let registry = FactCollectorRegistry::new(); // no data collectors

    let fact = soll_facts::extract::extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    );

    assert!(
        fact.is_none(),
        "JSON file with no matching collector should still return None"
    );
    assert!(diagnostics.is_empty());
}

#[test]
fn extract_json_with_matching_collector_returns_some_with_annotations() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/package.json");
    let json_content = r#"{"name":"my-app","version":"2.0.0"}"#;
    fs.add_file("/project/package.json", json_content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/package.json", &mut interner);

    let registry =
        FactCollectorRegistry::new().add(JsonDataCollector::new("**/package.json", "json.content"));

    let fact = soll_facts::extract::extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    );

    assert!(
        fact.is_some(),
        "JSON file with matching collector should return Some"
    );
    let fact = fact.unwrap();
    assert_eq!(fact.path.as_str(), "package.json");
    assert_eq!(
        fact.category,
        FileCategory::Data(soll_core::category::DataLanguage::Json)
    );
    assert!(
        diagnostics.is_empty(),
        "no diagnostics expected for valid JSON"
    );

    // The collector should have stored an annotation under "json.content".
    let annotation: Option<String> = fact.annotations.get("json.content");
    assert!(
        annotation.is_some(),
        "collector should have stored annotation under 'json.content'"
    );
}

#[test]
fn extract_json_with_non_matching_collector_returns_none() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/tsconfig.json");
    fs.add_file("/project/tsconfig.json", r#"{"compilerOptions":{}}"#);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/tsconfig.json", &mut interner);

    // Collector only matches package.json, not tsconfig.json
    let registry =
        FactCollectorRegistry::new().add(JsonDataCollector::new("**/package.json", "json.content"));

    let fact = soll_facts::extract::extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    );

    assert!(
        fact.is_none(),
        "JSON file not matched by any data_file_filter should return None"
    );
}

#[test]
fn extract_json_with_source_only_collector_returns_none() {
    // A source-only collector should not cause JSON files to be returned.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/package.json");
    fs.add_file("/project/package.json", r#"{"name":"test"}"#);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/package.json", &mut interner);

    let registry = FactCollectorRegistry::new().add(SourceOnlyCollector);

    let fact = soll_facts::extract::extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    );

    assert!(
        fact.is_none(),
        "a source-only collector should not cause JSON files to be processed"
    );
}

#[test]
fn extract_json_file_has_empty_imports_and_exports() {
    // Data files have no imports or exports.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/package.json");
    let json_content = r#"{"dependencies":{"react":"^18.0.0"}}"#;
    fs.add_file("/project/package.json", json_content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/package.json", &mut interner);

    let registry =
        FactCollectorRegistry::new().add(JsonDataCollector::new("**/*.json", "json.all"));

    let fact = soll_facts::extract::extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    )
    .expect("should return Some");

    assert!(fact.parsed.imports.is_empty(), "JSON files have no imports");
    assert!(fact.parsed.exports.is_empty(), "JSON files have no exports");
    assert!(
        !fact.parsed.imports.iter().any(|i| i.is_dynamic),
        "JSON files have no dynamic imports"
    );
}

#[test]
fn extract_invalid_json_returns_none_with_diagnostic() {
    // Malformed JSON should not crash — it should produce a diagnostic and return None.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/package.json");
    fs.add_file("/project/package.json", "{invalid json}");

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/package.json", &mut interner);

    let registry =
        FactCollectorRegistry::new().add(JsonDataCollector::new("**/package.json", "json.content"));

    let fact = soll_facts::extract::extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    );

    assert!(fact.is_none(), "invalid JSON should return None");
    assert_eq!(diagnostics.len(), 1, "should push exactly one diagnostic");
}

#[test]
fn defaults_registry_with_source_only_does_not_process_json() {
    // The built-in defaults registry has no data_file_filter collectors.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/package.json");
    fs.add_file("/project/package.json", r#"{"name":"test"}"#);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/package.json", &mut interner);

    let registry = FactCollectorRegistry::new().with_defaults();

    let fact = soll_facts::extract::extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    );

    assert!(
        fact.is_none(),
        "defaults registry has no data_file_filter collectors, so JSON files should still return None"
    );
}
