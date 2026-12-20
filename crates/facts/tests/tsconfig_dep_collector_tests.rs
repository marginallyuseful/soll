//! Tests for `TsconfigDepCollector`.
//!
//! Verifies that the collector:
//! 1. Reports the correct name and metadata.
//! 2. Returns no source languages (data-file-only collector).
//! 3. Returns `AstRequirement::None`.
//! 4. Returns `file_filter` as `None` (not a source-file collector).
//! 5. Returns a `data_file_filter` matching `**/tsconfig.json` and
//!    `**/tsconfig.*.json`.
//! 6. Always sets [`TSCONFIG_DEP_KEY`] to [`TSCONFIG_DEP_VALUE`].
//! 7. Sets [`TSCONFIG_EXTENDS_KEY`] when `extends` is a string.
//! 8. Sets [`TSCONFIG_EXTENDS_KEY`] to the first element when `extends` is
//!    an array (TS 5.0 multi-extends).
//! 9. Does not set [`TSCONFIG_EXTENDS_KEY`] when `extends` is absent.
//! 10. Returns default output for non-JSON AST contexts.
//! 11. Is registered in `FactCollectorRegistry::with_defaults()`.
mod common;

use common::collect_for_test;
use serde_json::json;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::{
    registry::FactCollectorRegistry,
    traits::{AstContext, AstRequirement, CollectorContext, FactCollector},
    tsconfig_dep::{
        TsconfigDepCollector, TSCONFIG_DEP_KEY, TSCONFIG_DEP_VALUE, TSCONFIG_EXTENDS_KEY,
    },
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

/// Run the collector with an `AstContext::Json` value and return the annotations.
fn collect_json(path_str: &str, value: &serde_json::Value) -> soll_core::annotations::Annotations {
    let path = rel_path(path_str);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let ctx = CollectorContext {
        ast: AstContext::Json { value },
        source: "",
        path: &path,
        file_id: file_id(),
        imports: &[],
    };

    collect_for_test(
        &TsconfigDepCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    )
    .annotations
}

/// Run the collector with `AstContext::None` and return the annotations.
fn collect_none(path_str: &str) -> soll_core::annotations::Annotations {
    let path = rel_path(path_str);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let ctx = CollectorContext {
        ast: AstContext::None,
        source: "",
        path: &path,
        file_id: file_id(),
        imports: &[],
    };

    collect_for_test(
        &TsconfigDepCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    )
    .annotations
}

// ---------------------------------------------------------------------------
// Section 1: Trait metadata
// ---------------------------------------------------------------------------

#[test]
fn tsconfig_dep_collector_name_is_tsconfig_dep() {
    assert_eq!(TsconfigDepCollector::new().name(), "TsconfigDep");
}

#[test]
fn tsconfig_dep_collector_languages_is_empty() {
    assert!(TsconfigDepCollector::new().languages().is_empty());
}

#[test]
fn tsconfig_dep_collector_ast_requirement_is_none() {
    assert_eq!(
        TsconfigDepCollector::new().ast_requirement(),
        AstRequirement::None
    );
}

#[test]
fn tsconfig_dep_collector_file_filter_is_none() {
    assert!(TsconfigDepCollector::new().file_filter().is_none());
}

// ---------------------------------------------------------------------------
// Section 2: data_file_filter matches tsconfig*.json files
// ---------------------------------------------------------------------------

#[test]
fn data_file_filter_matches_tsconfig_json() {
    let collector = TsconfigDepCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(filter.matches(&rel_path("tsconfig.json")));
    assert!(filter.matches(&rel_path("packages/web/tsconfig.json")));
    assert!(filter.matches(&rel_path("apps/api/tsconfig.json")));
}

#[test]
fn data_file_filter_matches_tsconfig_variant_json() {
    let collector = TsconfigDepCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(filter.matches(&rel_path("tsconfig.base.json")));
    assert!(filter.matches(&rel_path("tsconfig.build.json")));
    assert!(filter.matches(&rel_path("tsconfig.test.json")));
    assert!(filter.matches(&rel_path("packages/lib/tsconfig.lib.json")));
}

#[test]
fn data_file_filter_does_not_match_other_json_files() {
    let collector = TsconfigDepCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(!filter.matches(&rel_path("package.json")));
    assert!(!filter.matches(&rel_path("bunfig.toml")));
    assert!(!filter.matches(&rel_path("jest.config.ts")));
    assert!(!filter.matches(&rel_path("src/foo.ts")));
    // Must not match bare `.json` or other json names.
    assert!(!filter.matches(&rel_path("tsconfig")));
}

// ---------------------------------------------------------------------------
// Section 3: collect always sets TSCONFIG_DEP_KEY
// ---------------------------------------------------------------------------

#[test]
fn collect_sets_tsconfig_dep_annotation_for_simple_tsconfig() {
    let value = json!({ "compilerOptions": {} });
    let annotations = collect_json("tsconfig.json", &value);
    let marker: Option<String> = annotations.get(&TSCONFIG_DEP_KEY);
    assert_eq!(
        marker.as_deref(),
        Some(TSCONFIG_DEP_VALUE),
        "TSCONFIG_DEP_KEY should always be set to TSCONFIG_DEP_VALUE"
    );
}

#[test]
fn collect_sets_tsconfig_dep_annotation_for_variant_tsconfig() {
    let value = json!({});
    let annotations = collect_json("tsconfig.base.json", &value);
    let marker: Option<String> = annotations.get(&TSCONFIG_DEP_KEY);
    assert_eq!(marker.as_deref(), Some(TSCONFIG_DEP_VALUE));
}

#[test]
fn collect_sets_tsconfig_dep_even_for_empty_json() {
    let value = json!({});
    let annotations = collect_json("tsconfig.json", &value);
    let marker: Option<String> = annotations.get(&TSCONFIG_DEP_KEY);
    assert_eq!(marker.as_deref(), Some(TSCONFIG_DEP_VALUE));
}

// ---------------------------------------------------------------------------
// Section 4: collect sets TSCONFIG_EXTENDS_KEY when extends is present
// ---------------------------------------------------------------------------

#[test]
fn collect_sets_extends_key_for_string_extends() {
    let value = json!({
        "extends": "./tsconfig.base.json",
        "compilerOptions": {}
    });
    let annotations = collect_json("apps/web/tsconfig.json", &value);
    let extends: Option<String> = annotations.get(&TSCONFIG_EXTENDS_KEY);
    assert_eq!(
        extends.as_deref(),
        Some("./tsconfig.base.json"),
        "extends string should be stored as-is"
    );
}

#[test]
fn collect_sets_extends_key_for_bare_package_extends() {
    // Extending an npm package tsconfig (common pattern).
    let value = json!({ "extends": "@tsconfig/strictest/tsconfig.json" });
    let annotations = collect_json("tsconfig.json", &value);
    let extends: Option<String> = annotations.get(&TSCONFIG_EXTENDS_KEY);
    assert_eq!(
        extends.as_deref(),
        Some("@tsconfig/strictest/tsconfig.json")
    );
}

#[test]
fn collect_sets_extends_key_to_first_element_for_array_extends() {
    // TS 5.0 multi-extends — only the first element is stored.
    let value = json!({
        "extends": ["./tsconfig.base.json", "./tsconfig.paths.json"]
    });
    let annotations = collect_json("tsconfig.json", &value);
    let extends: Option<String> = annotations.get(&TSCONFIG_EXTENDS_KEY);
    assert_eq!(
        extends.as_deref(),
        Some("./tsconfig.base.json"),
        "only the first array element should be stored"
    );
}

// ---------------------------------------------------------------------------
// Section 5: collect does NOT set TSCONFIG_EXTENDS_KEY when extends is absent
// ---------------------------------------------------------------------------

#[test]
fn collect_does_not_set_extends_key_when_extends_absent() {
    let value = json!({ "compilerOptions": { "strict": true } });
    let annotations = collect_json("tsconfig.json", &value);
    let extends: Option<String> = annotations.get(&TSCONFIG_EXTENDS_KEY);
    assert!(
        extends.is_none(),
        "TSCONFIG_EXTENDS_KEY should not be set when extends is absent"
    );
}

#[test]
fn collect_does_not_set_extends_key_for_non_string_non_array_extends() {
    // Unlikely in practice, but guard against malformed JSON.
    let value = json!({ "extends": 42 });
    let annotations = collect_json("tsconfig.json", &value);
    let extends: Option<String> = annotations.get(&TSCONFIG_EXTENDS_KEY);
    assert!(
        extends.is_none(),
        "numeric extends value should not be stored"
    );
}

// ---------------------------------------------------------------------------
// Section 6: non-JSON AST context returns default output
// ---------------------------------------------------------------------------

#[test]
fn collect_returns_default_for_none_ast_context() {
    let annotations = collect_none("tsconfig.json");
    let marker: Option<String> = annotations.get(&TSCONFIG_DEP_KEY);
    assert!(
        marker.is_none(),
        "AstContext::None should not produce any annotations"
    );
}

#[test]
fn collect_produces_no_import_actions() {
    let value = json!({ "extends": "./tsconfig.base.json" });
    let path = rel_path("tsconfig.json");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let ctx = CollectorContext {
        ast: AstContext::Json { value: &value },
        source: "",
        path: &path,
        file_id: file_id(),
        imports: &[],
    };

    let output = collect_for_test(
        &TsconfigDepCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    assert!(
        output.import_actions.is_empty(),
        "TsconfigDepCollector should not produce import actions"
    );
    assert!(diagnostics.is_empty(), "no diagnostics expected");
}

// ---------------------------------------------------------------------------
// Section 7: Registry integration
// ---------------------------------------------------------------------------

#[test]
fn with_defaults_includes_tsconfig_dep_collector() {
    let registry = FactCollectorRegistry::new().with_defaults();
    let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
    assert!(
        names.contains(&"TsconfigDep"),
        "with_defaults() should register TsconfigDepCollector; found: {:?}",
        names
    );
}
