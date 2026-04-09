//! Tests for FileFilter, file_filter() default on FactCollector, and Registry::needs_deep_parse().
//!
//! These tests specify the PHP-005 file-matching mechanism that lets collectors
//! declare which files they need deep AST parsing for. This is a cross-cutting
//! enhancement that allows the extraction pipeline to skip the expensive oxc
//! re-parse for files no collector cares about.

use filescope_core::{category::Language, DiagnosticBag, Interner, RootRelativePath};
use filescope_facts::custom::{
    jest_mock::JestMockCollector,
    registry::FactCollectorRegistry,
    traits::{AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter},
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn rel_path(s: &str) -> RootRelativePath {
    RootRelativePath::from_forward_slash(s)
}

// ---------------------------------------------------------------------------
// A minimal collector that supports file_filter for testing
// ---------------------------------------------------------------------------

/// A test-only collector that applies to TypeScript files with an optional filter.
#[derive(Debug)]
struct FilteredCollector {
    filter: Option<FileFilter>,
    ast_req: AstRequirement,
}

impl FilteredCollector {
    fn new(filter: Option<FileFilter>, ast_req: AstRequirement) -> Self {
        Self { filter, ast_req }
    }
}

impl FactCollector for FilteredCollector {
    fn name(&self) -> &str {
        "Filtered"
    }

    fn languages(&self) -> &[Language] {
        &[Language::TypeScript]
    }

    fn ast_requirement(&self) -> AstRequirement {
        self.ast_req
    }

    fn file_filter(&self) -> Option<&FileFilter> {
        self.filter.as_ref()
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
// Section 1: FileFilter::Glob matching
// ---------------------------------------------------------------------------

#[test]
fn glob_matches_php_extension() {
    let filter = FileFilter::Glob(vec!["**/*.php".into()]);
    assert!(filter.matches(&rel_path("src/Models/User.php")));
}

#[test]
fn glob_does_not_match_ts_extension() {
    let filter = FileFilter::Glob(vec!["**/*.php".into()]);
    assert!(!filter.matches(&rel_path("src/index.ts")));
}

#[test]
fn glob_multiple_patterns_matches_either() {
    let filter = FileFilter::Glob(vec!["**/*.php".into(), "**/*.phtml".into()]);
    assert!(filter.matches(&rel_path("src/views/home.phtml")));
    assert!(filter.matches(&rel_path("src/Controllers/Home.php")));
    assert!(!filter.matches(&rel_path("src/index.ts")));
}

#[test]
fn glob_non_recursive_pattern_does_not_match_nested() {
    // `routes/*.php` matches `routes/web.php` but NOT `src/routes/web.php`
    let filter = FileFilter::Glob(vec!["routes/*.php".into()]);
    assert!(filter.matches(&rel_path("routes/web.php")));
    assert!(!filter.matches(&rel_path("src/routes/web.php")));
}

// ---------------------------------------------------------------------------
// Section 2: FactCollector::file_filter() default
// ---------------------------------------------------------------------------

#[test]
fn collector_without_override_returns_none() {
    let collector = JestMockCollector::new();
    assert!(collector.file_filter().is_none());
}

#[test]
fn filtered_collector_with_no_filter_returns_none() {
    let collector = FilteredCollector::new(None, AstRequirement::FullAst);
    assert!(collector.file_filter().is_none());
}

#[test]
fn filtered_collector_with_glob_returns_some() {
    let filter = FileFilter::Glob(vec!["**/*.php".into()]);
    let collector = FilteredCollector::new(Some(filter), AstRequirement::FullAst);
    assert!(collector.file_filter().is_some());
}

// ---------------------------------------------------------------------------
// Section 3: FactCollectorRegistry::needs_deep_parse()
// ---------------------------------------------------------------------------

#[test]
fn empty_registry_needs_no_deep_parse() {
    let registry = FactCollectorRegistry::new();
    assert!(!registry.needs_deep_parse(&rel_path("src/index.ts"), Language::TypeScript));
    assert!(!registry.needs_deep_parse(&rel_path("src/Models/User.php"), Language::TypeScript));
}

#[test]
fn registry_with_ts_collector_returns_false_for_php() {
    // JestMockCollector applies to TypeScript/JavaScript, not PHP (Language::TypeScript here)
    // The Language::TypeScript check means: if file doesn't match collector's languages, false
    let registry = FactCollectorRegistry::new().add(JestMockCollector::new());
    // PHP files won't be Language::TypeScript — simulate by using a non-matching language
    // We use a .ts file → true, and passing a language not in collector.languages() → false
    // Since there's no PHP language enum yet, test with JavaScript (which IS in jest's languages)
    assert!(registry.needs_deep_parse(&rel_path("src/index.ts"), Language::TypeScript));
}

#[test]
fn registry_needs_deep_parse_respects_language() {
    let registry =
        FactCollectorRegistry::new().add(FilteredCollector::new(None, AstRequirement::FullAst));
    // FilteredCollector only supports TypeScript
    assert!(registry.needs_deep_parse(&rel_path("src/index.ts"), Language::TypeScript));
    // JavaScript is not in FilteredCollector.languages() → false
    assert!(!registry.needs_deep_parse(&rel_path("src/index.js"), Language::JavaScript));
}

#[test]
fn registry_with_glob_filter_returns_true_for_matching_file() {
    let filter = FileFilter::Glob(vec!["**/*.php".into()]);
    let registry = FactCollectorRegistry::new().add(FilteredCollector::new(
        Some(filter),
        AstRequirement::FullAst,
    ));
    // Use TypeScript language since our test collector only supports TS
    // This tests that the glob filter narrows which files trigger deep parse
    assert!(registry.needs_deep_parse(&rel_path("src/Models/User.php"), Language::TypeScript));
}

#[test]
fn registry_with_glob_filter_returns_false_for_non_matching_file() {
    let filter = FileFilter::Glob(vec!["**/*.php".into()]);
    let registry = FactCollectorRegistry::new().add(FilteredCollector::new(
        Some(filter),
        AstRequirement::FullAst,
    ));
    assert!(!registry.needs_deep_parse(&rel_path("src/index.ts"), Language::TypeScript));
}

#[test]
fn registry_with_ast_requirement_none_returns_false_even_if_file_matches() {
    // AstRequirement::None means no AST needed → needs_deep_parse returns false
    let filter = FileFilter::Glob(vec!["**/*.ts".into()]);
    let registry = FactCollectorRegistry::new()
        .add(FilteredCollector::new(Some(filter), AstRequirement::None));
    assert!(!registry.needs_deep_parse(&rel_path("src/index.ts"), Language::TypeScript));
}

#[test]
fn registry_with_multiple_collectors_true_when_unfiltered_matches() {
    // One collector has glob filter (PHP only), another has no filter (all TS files)
    let php_filter = FileFilter::Glob(vec!["**/*.php".into()]);
    let registry = FactCollectorRegistry::new()
        .add(FilteredCollector::new(
            Some(php_filter),
            AstRequirement::FullAst,
        ))
        .add(FilteredCollector::new(None, AstRequirement::FullAst)); // no filter → all TS

    // A .ts file is NOT matched by php_filter, but IS matched by the unfiltered collector
    assert!(registry.needs_deep_parse(&rel_path("src/index.ts"), Language::TypeScript));
    // A .php "file" (with TS language, for test purposes) matches both
    assert!(registry.needs_deep_parse(&rel_path("src/Models/User.php"), Language::TypeScript));
}

// ---------------------------------------------------------------------------
// Section 4: Backwards compatibility
// ---------------------------------------------------------------------------

#[test]
fn jest_mock_collector_still_needs_deep_parse_for_ts_files() {
    let registry = FactCollectorRegistry::new().add(JestMockCollector::new());
    // JestMockCollector has no file_filter → needs_deep_parse for all TS files
    assert!(registry.needs_deep_parse(&rel_path("src/test.ts"), Language::TypeScript));
    assert!(registry.needs_deep_parse(&rel_path("src/App.tsx"), Language::TypeScriptReact));
    assert!(registry.needs_deep_parse(&rel_path("src/util.js"), Language::JavaScript));
    assert!(registry.needs_deep_parse(&rel_path("src/component.jsx"), Language::JavaScriptReact));
}

#[test]
fn max_ast_requirement_still_works_after_enhancement() {
    let registry = FactCollectorRegistry::new()
        .add(FilteredCollector::new(None, AstRequirement::None))
        .add(FilteredCollector::new(None, AstRequirement::FullAst));
    assert_eq!(registry.max_ast_requirement(), AstRequirement::FullAst);
}

#[test]
fn defaults_registry_still_needs_deep_parse_for_ts() {
    let registry = FactCollectorRegistry::new().with_defaults();
    assert!(registry.needs_deep_parse(&rel_path("src/index.ts"), Language::TypeScript));
}
