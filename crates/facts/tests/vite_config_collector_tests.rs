//! Tests for `ViteConfigCollector`.
//!
//! Verifies that the collector:
//! 1. Reports the correct name and metadata.
//! 2. Returns the correct languages (TypeScript and JavaScript).
//! 3. Returns `AstRequirement::None`.
//! 4. Returns a `file_filter` matching `**/vite.config.*`.
//! 5. Sets the `vite_config` annotation on matching files.
//! 6. Returns empty output for non-matching AST contexts (None variant works fine).
//! 7. Is registered in `FactCollectorRegistry::with_defaults()`.
mod common;

use common::collect_for_test;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, Language, RootRelativePath};
use soll_facts::custom::{
    registry::FactCollectorRegistry,
    traits::{AstContext, AstRequirement, CollectorContext, FactCollector},
    vite_config::{ViteConfigCollector, VITE_CONFIG_KEY, VITE_CONFIG_VALUE},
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
        &ViteConfigCollector::new(),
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
fn vite_config_collector_name_is_vite_config() {
    assert_eq!(ViteConfigCollector::new().name(), "ViteConfig");
}

#[test]
fn vite_config_collector_languages_are_ts_and_js() {
    let collector = ViteConfigCollector::new();
    let langs = collector.languages();
    assert!(langs.contains(&Language::TypeScript));
    assert!(langs.contains(&Language::JavaScript));
}

#[test]
fn vite_config_collector_ast_requirement_is_none() {
    assert_eq!(
        ViteConfigCollector::new().ast_requirement(),
        AstRequirement::None
    );
}

#[test]
fn vite_config_collector_data_file_filter_is_none() {
    assert!(ViteConfigCollector::new().data_file_filter().is_none());
}

// ---------------------------------------------------------------------------
// Section 2: file_filter matches vite.config.* extensions
// ---------------------------------------------------------------------------

#[test]
fn file_filter_matches_vite_config_ts() {
    let collector = ViteConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vite.config.ts")));
    assert!(filter.matches(&rel_path("packages/app/vite.config.ts")));
}

#[test]
fn file_filter_matches_vite_config_js() {
    let collector = ViteConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vite.config.js")));
}

#[test]
fn file_filter_matches_vite_config_mjs() {
    let collector = ViteConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vite.config.mjs")));
}

#[test]
fn file_filter_matches_vite_config_mts() {
    let collector = ViteConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vite.config.mts")));
}

#[test]
fn file_filter_matches_vite_config_cjs() {
    let collector = ViteConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vite.config.cjs")));
}

#[test]
fn file_filter_matches_vite_config_cts() {
    let collector = ViteConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vite.config.cts")));
}

#[test]
fn file_filter_matches_nested_vite_config() {
    let collector = ViteConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("apps/frontend/vite.config.ts")));
    assert!(filter.matches(&rel_path("packages/ui/vite.config.mts")));
}

#[test]
fn file_filter_does_not_match_other_files() {
    let collector = ViteConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(!filter.matches(&rel_path("src/foo.ts")));
    assert!(!filter.matches(&rel_path("vitest.config.ts")));
    assert!(!filter.matches(&rel_path("jest.config.ts")));
    assert!(!filter.matches(&rel_path("vite.setup.ts")));
}

// ---------------------------------------------------------------------------
// Section 3: collect sets the vite_config annotation
// ---------------------------------------------------------------------------

#[test]
fn collect_sets_vite_config_annotation_for_ts_file() {
    let annotations = collect_none("vite.config.ts");
    let value: Option<String> = annotations.get(&VITE_CONFIG_KEY);
    assert_eq!(
        value.as_deref(),
        Some(VITE_CONFIG_VALUE),
        "vite_config annotation should be set to VITE_CONFIG_VALUE"
    );
}

#[test]
fn collect_sets_vite_config_annotation_for_mts_file() {
    let annotations = collect_none("vite.config.mts");
    let value: Option<String> = annotations.get(&VITE_CONFIG_KEY);
    assert_eq!(value.as_deref(), Some(VITE_CONFIG_VALUE));
}

#[test]
fn collect_sets_vite_config_annotation_for_nested_file() {
    let annotations = collect_none("packages/app/vite.config.ts");
    let value: Option<String> = annotations.get(&VITE_CONFIG_KEY);
    assert_eq!(value.as_deref(), Some(VITE_CONFIG_VALUE));
}

#[test]
fn collect_produces_no_import_actions() {
    let path = rel_path("vite.config.ts");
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
        &ViteConfigCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    assert!(
        output.import_actions.is_empty(),
        "ViteConfigCollector should not produce import actions"
    );
    assert!(diagnostics.is_empty(), "no diagnostics expected");
}

// ---------------------------------------------------------------------------
// Section 4: Registry integration
// ---------------------------------------------------------------------------

#[test]
fn with_defaults_includes_vite_config_collector() {
    let registry = FactCollectorRegistry::new().with_defaults();
    let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
    assert!(
        names.contains(&"ViteConfig"),
        "with_defaults() should register ViteConfigCollector; found: {:?}",
        names
    );
}
