//! Tests for `CssPipelineCollector`.
//!
//! Verifies that the collector:
//! 1. Reports the correct name and metadata.
//! 2. Returns the correct languages (TypeScript and JavaScript).
//! 3. Returns `AstRequirement::None`.
//! 4. Returns a `file_filter` matching `**/postcss.config.*` and `**/tailwind.config.*`.
//! 5. Sets the `css_pipeline_config` annotation on matching files.
//! 6. Does NOT match unrelated files.
//! 7. Is registered in `FactCollectorRegistry::with_defaults()`.
mod common;

use common::collect_for_test;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, Language, RootRelativePath};
use soll_facts::custom::{
    css_pipeline::{CssPipelineCollector, CSS_PIPELINE_CONFIG_KEY, CSS_PIPELINE_CONFIG_VALUE},
    registry::FactCollectorRegistry,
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
        &CssPipelineCollector::new(),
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
fn css_pipeline_collector_name_is_css_pipeline() {
    assert_eq!(CssPipelineCollector::new().name(), "CssPipeline");
}

#[test]
fn css_pipeline_collector_languages_are_ts_and_js() {
    let collector = CssPipelineCollector::new();
    let langs = collector.languages();
    assert!(langs.contains(&Language::TypeScript));
    assert!(langs.contains(&Language::JavaScript));
}

#[test]
fn css_pipeline_collector_ast_requirement_is_none() {
    assert_eq!(
        CssPipelineCollector::new().ast_requirement(),
        AstRequirement::None
    );
}

#[test]
fn css_pipeline_collector_data_file_filter_is_none() {
    assert!(CssPipelineCollector::new().data_file_filter().is_none());
}

// ---------------------------------------------------------------------------
// Section 2: file_filter matches postcss.config.* extensions
// ---------------------------------------------------------------------------

#[test]
fn file_filter_matches_postcss_config_js() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("postcss.config.js")));
}

#[test]
fn file_filter_matches_postcss_config_cjs() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("postcss.config.cjs")));
}

#[test]
fn file_filter_matches_postcss_config_mjs() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("postcss.config.mjs")));
}

#[test]
fn file_filter_matches_postcss_config_ts() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("postcss.config.ts")));
}

#[test]
fn file_filter_matches_postcss_config_cts() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("postcss.config.cts")));
}

#[test]
fn file_filter_matches_postcss_config_mts() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("postcss.config.mts")));
}

// ---------------------------------------------------------------------------
// Section 3: file_filter matches tailwind.config.* extensions
// ---------------------------------------------------------------------------

#[test]
fn file_filter_matches_tailwind_config_js() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("tailwind.config.js")));
}

#[test]
fn file_filter_matches_tailwind_config_cjs() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("tailwind.config.cjs")));
}

#[test]
fn file_filter_matches_tailwind_config_mjs() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("tailwind.config.mjs")));
}

#[test]
fn file_filter_matches_tailwind_config_ts() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("tailwind.config.ts")));
}

#[test]
fn file_filter_matches_tailwind_config_cts() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("tailwind.config.cts")));
}

#[test]
fn file_filter_matches_tailwind_config_mts() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("tailwind.config.mts")));
}

// ---------------------------------------------------------------------------
// Section 4: file_filter matches nested paths
// ---------------------------------------------------------------------------

#[test]
fn file_filter_matches_nested_postcss_config() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("apps/frontend/postcss.config.ts")));
    assert!(filter.matches(&rel_path("packages/ui/postcss.config.mts")));
}

#[test]
fn file_filter_matches_nested_tailwind_config() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("apps/frontend/tailwind.config.ts")));
    assert!(filter.matches(&rel_path("packages/ui/tailwind.config.js")));
}

// ---------------------------------------------------------------------------
// Section 5: file_filter does NOT match unrelated files
// ---------------------------------------------------------------------------

#[test]
fn file_filter_does_not_match_other_files() {
    let collector = CssPipelineCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(!filter.matches(&rel_path("src/foo.ts")));
    assert!(!filter.matches(&rel_path("vite.config.ts")));
    assert!(!filter.matches(&rel_path("jest.config.ts")));
    assert!(!filter.matches(&rel_path("vitest.config.ts")));
    assert!(!filter.matches(&rel_path("postcss.setup.ts")));
    assert!(!filter.matches(&rel_path("tailwind.setup.ts")));
}

// ---------------------------------------------------------------------------
// Section 6: collect sets the css_pipeline_config annotation
// ---------------------------------------------------------------------------

#[test]
fn collect_sets_css_pipeline_annotation_for_postcss_config_js() {
    let annotations = collect_none("postcss.config.js");
    let value: Option<String> = annotations.get(&CSS_PIPELINE_CONFIG_KEY);
    assert_eq!(
        value.as_deref(),
        Some(CSS_PIPELINE_CONFIG_VALUE),
        "css_pipeline_config annotation should be set to CSS_PIPELINE_CONFIG_VALUE"
    );
}

#[test]
fn collect_sets_css_pipeline_annotation_for_tailwind_config_ts() {
    let annotations = collect_none("tailwind.config.ts");
    let value: Option<String> = annotations.get(&CSS_PIPELINE_CONFIG_KEY);
    assert_eq!(value.as_deref(), Some(CSS_PIPELINE_CONFIG_VALUE));
}

#[test]
fn collect_sets_css_pipeline_annotation_for_nested_file() {
    let annotations = collect_none("packages/app/postcss.config.mts");
    let value: Option<String> = annotations.get(&CSS_PIPELINE_CONFIG_KEY);
    assert_eq!(value.as_deref(), Some(CSS_PIPELINE_CONFIG_VALUE));
}

#[test]
fn collect_produces_no_import_actions() {
    let path = rel_path("postcss.config.ts");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    let ctx = CollectorContext {
        ast: AstContext::None,
        source: "",
        path: &path,
        file_id: file_id(),
        imports: &[],
    };

    let output = collect_for_test(
        &CssPipelineCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    assert!(
        output.import_actions.is_empty(),
        "CssPipelineCollector should not produce import actions"
    );
    assert!(diagnostics.is_empty(), "no diagnostics expected");
}

// ---------------------------------------------------------------------------
// Section 7: Registry integration
// ---------------------------------------------------------------------------

#[test]
fn with_defaults_includes_css_pipeline_collector() {
    let registry = FactCollectorRegistry::new().with_defaults();
    let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
    assert!(
        names.contains(&"CssPipeline"),
        "with_defaults() should register CssPipelineCollector; found: {:?}",
        names
    );
}
