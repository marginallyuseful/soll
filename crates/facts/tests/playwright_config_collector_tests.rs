//! Tests for `PlaywrightConfigCollector`.
//!
//! Verifies that the collector:
//! 1. Reports the correct name and metadata.
//! 2. Returns the correct languages (TypeScript and JavaScript).
//! 3. Returns `AstRequirement::None`.
//! 4. Returns a `file_filter` matching `**/playwright.config.*` and well-known setup files.
//! 5. Sets the `playwright_config` annotation on `playwright.config.*` files.
//! 6. Sets the `playwright_setup` annotation on setup/teardown files.
//! 7. Does NOT match unrelated files.
//! 8. Is registered in `FactCollectorRegistry::with_defaults()`.
mod common;

use common::collect_for_test;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, Language, RootRelativePath};
use soll_facts::custom::{
    playwright_config::{
        PlaywrightConfigCollector, PLAYWRIGHT_CONFIG_KEY, PLAYWRIGHT_CONFIG_VALUE,
        PLAYWRIGHT_SETUP_KEY, PLAYWRIGHT_SETUP_VALUE,
    },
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
        &PlaywrightConfigCollector::new(),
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
fn playwright_config_collector_name_is_playwright_config() {
    assert_eq!(PlaywrightConfigCollector::new().name(), "PlaywrightConfig");
}

#[test]
fn playwright_config_collector_languages_are_ts_and_js() {
    let collector = PlaywrightConfigCollector::new();
    let langs = collector.languages();
    assert!(langs.contains(&Language::TypeScript));
    assert!(langs.contains(&Language::JavaScript));
}

#[test]
fn playwright_config_collector_ast_requirement_is_none() {
    assert_eq!(
        PlaywrightConfigCollector::new().ast_requirement(),
        AstRequirement::None
    );
}

#[test]
fn playwright_config_collector_data_file_filter_is_none() {
    assert!(PlaywrightConfigCollector::new()
        .data_file_filter()
        .is_none());
}

// ---------------------------------------------------------------------------
// Section 2: file_filter matches playwright.config.* files
// ---------------------------------------------------------------------------

#[test]
fn file_filter_matches_playwright_config_ts() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("playwright.config.ts")));
}

#[test]
fn file_filter_matches_playwright_config_js() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("playwright.config.js")));
}

#[test]
fn file_filter_matches_playwright_config_mjs() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("playwright.config.mjs")));
}

#[test]
fn file_filter_matches_playwright_config_mts() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("playwright.config.mts")));
}

#[test]
fn file_filter_matches_nested_playwright_config() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("packages/app/playwright.config.ts")));
    assert!(filter.matches(&rel_path("apps/e2e/playwright.config.js")));
}

// ---------------------------------------------------------------------------
// Section 3: file_filter matches setup/teardown files
// ---------------------------------------------------------------------------

#[test]
fn file_filter_matches_global_setup_ts() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("global-setup.ts")));
}

#[test]
fn file_filter_matches_global_setup_js() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("global-setup.js")));
}

#[test]
fn file_filter_matches_global_teardown_ts() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("global-teardown.ts")));
}

#[test]
fn file_filter_matches_global_teardown_js() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("global-teardown.js")));
}

#[test]
fn file_filter_matches_playwright_global_setup_ts() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("playwright-global-setup.ts")));
}

#[test]
fn file_filter_matches_playwright_global_setup_js() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("playwright-global-setup.js")));
}

#[test]
fn file_filter_matches_nested_setup_files() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("e2e/global-setup.ts")));
    assert!(filter.matches(&rel_path("packages/app/global-teardown.js")));
    assert!(filter.matches(&rel_path("tests/playwright-global-setup.ts")));
}

// ---------------------------------------------------------------------------
// Section 4: file_filter does NOT match unrelated files
// ---------------------------------------------------------------------------

#[test]
fn file_filter_does_not_match_other_files() {
    let collector = PlaywrightConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(!filter.matches(&rel_path("src/foo.ts")));
    assert!(!filter.matches(&rel_path("vite.config.ts")));
    assert!(!filter.matches(&rel_path("jest.config.ts")));
    assert!(!filter.matches(&rel_path("vitest.config.ts")));
    assert!(!filter.matches(&rel_path("setup.ts")));
    assert!(!filter.matches(&rel_path("teardown.ts")));
}

// ---------------------------------------------------------------------------
// Section 5: collect sets the playwright_config annotation
// ---------------------------------------------------------------------------

#[test]
fn collect_sets_playwright_config_annotation_for_ts_file() {
    let annotations = collect_none("playwright.config.ts");
    let value: Option<String> = annotations.get(&PLAYWRIGHT_CONFIG_KEY);
    assert_eq!(
        value.as_deref(),
        Some(PLAYWRIGHT_CONFIG_VALUE),
        "playwright_config annotation should be set to PLAYWRIGHT_CONFIG_VALUE"
    );
}

#[test]
fn collect_sets_playwright_config_annotation_for_js_file() {
    let annotations = collect_none("playwright.config.js");
    let value: Option<String> = annotations.get(&PLAYWRIGHT_CONFIG_KEY);
    assert_eq!(value.as_deref(), Some(PLAYWRIGHT_CONFIG_VALUE));
}

#[test]
fn collect_sets_playwright_config_annotation_for_nested_file() {
    let annotations = collect_none("packages/app/playwright.config.ts");
    let value: Option<String> = annotations.get(&PLAYWRIGHT_CONFIG_KEY);
    assert_eq!(value.as_deref(), Some(PLAYWRIGHT_CONFIG_VALUE));
}

#[test]
fn collect_does_not_set_setup_key_for_config_file() {
    let annotations = collect_none("playwright.config.ts");
    let value: Option<String> = annotations.get(&PLAYWRIGHT_SETUP_KEY);
    assert!(
        value.is_none(),
        "playwright_setup annotation should NOT be set on a config file"
    );
}

// ---------------------------------------------------------------------------
// Section 6: collect sets the playwright_setup annotation
// ---------------------------------------------------------------------------

#[test]
fn collect_sets_playwright_setup_annotation_for_global_setup_ts() {
    let annotations = collect_none("global-setup.ts");
    let value: Option<String> = annotations.get(&PLAYWRIGHT_SETUP_KEY);
    assert_eq!(
        value.as_deref(),
        Some(PLAYWRIGHT_SETUP_VALUE),
        "playwright_setup annotation should be set for global-setup.ts"
    );
}

#[test]
fn collect_sets_playwright_setup_annotation_for_global_teardown_js() {
    let annotations = collect_none("global-teardown.js");
    let value: Option<String> = annotations.get(&PLAYWRIGHT_SETUP_KEY);
    assert_eq!(value.as_deref(), Some(PLAYWRIGHT_SETUP_VALUE));
}

#[test]
fn collect_sets_playwright_setup_annotation_for_playwright_global_setup_ts() {
    let annotations = collect_none("playwright-global-setup.ts");
    let value: Option<String> = annotations.get(&PLAYWRIGHT_SETUP_KEY);
    assert_eq!(value.as_deref(), Some(PLAYWRIGHT_SETUP_VALUE));
}

#[test]
fn collect_sets_playwright_setup_annotation_for_nested_global_setup() {
    let annotations = collect_none("e2e/global-setup.ts");
    let value: Option<String> = annotations.get(&PLAYWRIGHT_SETUP_KEY);
    assert_eq!(value.as_deref(), Some(PLAYWRIGHT_SETUP_VALUE));
}

#[test]
fn collect_does_not_set_config_key_for_setup_file() {
    let annotations = collect_none("global-setup.ts");
    let value: Option<String> = annotations.get(&PLAYWRIGHT_CONFIG_KEY);
    assert!(
        value.is_none(),
        "playwright_config annotation should NOT be set on a setup file"
    );
}

// ---------------------------------------------------------------------------
// Section 7: collect produces no import actions
// ---------------------------------------------------------------------------

#[test]
fn collect_produces_no_import_actions() {
    let path = rel_path("playwright.config.ts");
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
        &PlaywrightConfigCollector::new(),
        &ctx,
        &mut interner,
        &mut diagnostics,
    );
    assert!(
        output.import_actions.is_empty(),
        "PlaywrightConfigCollector should not produce import actions"
    );
    assert!(diagnostics.is_empty(), "no diagnostics expected");
}

// ---------------------------------------------------------------------------
// Section 8: Registry integration
// ---------------------------------------------------------------------------

#[test]
fn with_defaults_includes_playwright_config_collector() {
    let registry = FactCollectorRegistry::new().with_defaults();
    let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
    assert!(
        names.contains(&"PlaywrightConfig"),
        "with_defaults() should register PlaywrightConfigCollector; found: {:?}",
        names
    );
}
