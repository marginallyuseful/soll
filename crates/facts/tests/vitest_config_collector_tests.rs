//! Tests for `VitestConfigCollector`.
//!
//! Verifies that the collector:
//! 1. Reports the correct name and metadata.
//! 2. Parses `vitest.config.ts` via the `TypeScript` AST context and stores a `"vitest_config"` annotation.
//! 3. Parses `vitest.workspace.ts` via the `TypeScript` AST context and stores a `"vitest_workspace"` annotation.
//! 4. Parses `vitest.workspace.json` via the `Json` AST context and stores a `"vitest_workspace"` annotation.
//! 5. Returns default output for non-matching AST contexts.
//! 6. Has the correct `file_filter` and `data_file_filter` glob patterns.
//! 7. Is registered in `FactCollectorRegistry::with_defaults()`.
mod common;

use common::collect_for_test;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, Language, RootRelativePath};
use soll_facts::custom::{
    registry::FactCollectorRegistry,
    traits::{AstContext, AstRequirement, CollectorContext, FactCollector},
    vitest_config::VitestConfigCollector,
};
use soll_vitest_config::{VitestConfig, VitestWorkspace};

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
        &VitestConfigCollector::new(),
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
        &VitestConfigCollector::new(),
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
fn vitest_config_collector_name_is_vitest_config() {
    assert_eq!(VitestConfigCollector::new().name(), "VitestConfig");
}

#[test]
fn vitest_config_collector_languages_are_js_ts_variants() {
    let collector = VitestConfigCollector::new();
    let langs = collector.languages();
    assert!(langs.contains(&Language::TypeScript));
    assert!(langs.contains(&Language::JavaScript));
    assert!(langs.contains(&Language::TypeScriptReact));
    assert!(langs.contains(&Language::JavaScriptReact));
}

#[test]
fn vitest_config_collector_ast_requirement_is_full_ast() {
    assert_eq!(
        VitestConfigCollector::new().ast_requirement(),
        AstRequirement::FullAst
    );
}

// ---------------------------------------------------------------------------
// Section 2: file_filter matches vitest.config.* and vitest.workspace.* (JS/TS)
// ---------------------------------------------------------------------------

#[test]
fn vitest_config_collector_file_filter_matches_vitest_config_ts() {
    let collector = VitestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vitest.config.ts")));
    assert!(filter.matches(&rel_path("packages/app/vitest.config.ts")));
}

#[test]
fn vitest_config_collector_file_filter_matches_vitest_config_js() {
    let collector = VitestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vitest.config.js")));
}

#[test]
fn vitest_config_collector_file_filter_matches_vitest_config_mjs() {
    let collector = VitestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vitest.config.mjs")));
}

#[test]
fn vitest_config_collector_file_filter_matches_vitest_config_cjs() {
    let collector = VitestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vitest.config.cjs")));
}

#[test]
fn vitest_config_collector_file_filter_matches_vitest_config_mts() {
    let collector = VitestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vitest.config.mts")));
}

#[test]
fn vitest_config_collector_file_filter_matches_vitest_workspace_ts() {
    let collector = VitestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vitest.workspace.ts")));
    assert!(filter.matches(&rel_path("packages/app/vitest.workspace.ts")));
}

#[test]
fn vitest_config_collector_file_filter_matches_vitest_workspace_js() {
    let collector = VitestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(filter.matches(&rel_path("vitest.workspace.js")));
}

#[test]
fn vitest_config_collector_file_filter_does_not_match_other_files() {
    let collector = VitestConfigCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");
    assert!(!filter.matches(&rel_path("src/foo.ts")));
    assert!(!filter.matches(&rel_path("vitest.config.json")));
    assert!(!filter.matches(&rel_path("vitest.setup.ts")));
    assert!(!filter.matches(&rel_path("jest.config.ts")));
}

// ---------------------------------------------------------------------------
// Section 3: data_file_filter matches vitest.workspace.json
// ---------------------------------------------------------------------------

#[test]
fn vitest_config_collector_data_file_filter_matches_vitest_workspace_json() {
    let collector = VitestConfigCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(filter.matches(&rel_path("vitest.workspace.json")));
    assert!(filter.matches(&rel_path("packages/web/vitest.workspace.json")));
}

#[test]
fn vitest_config_collector_data_file_filter_does_not_match_non_workspace_json() {
    let collector = VitestConfigCollector::new();
    let filter = collector
        .data_file_filter()
        .expect("data_file_filter should be Some");
    assert!(!filter.matches(&rel_path("package.json")));
    assert!(!filter.matches(&rel_path("vitest.config.json")));
    assert!(!filter.matches(&rel_path("vitest.workspace.ts")));
}

// ---------------------------------------------------------------------------
// Section 4: vitest.config.* stores vitest_config annotation
// ---------------------------------------------------------------------------

#[test]
fn vitest_config_collector_ts_config_with_setup_files_stores_annotation() {
    let source = r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    setupFiles: ["./setup.ts"],
  },
});
"#;
    let (annotations, diagnostics) = collect_ts(source, "vitest.config.ts");

    assert!(diagnostics.is_empty(), "no skipped keys, no diagnostics");

    let config: Option<VitestConfig> =
        annotations.get(&soll_facts::custom::vitest_config::VITEST_CONFIG);
    assert!(
        config.is_some(),
        "vitest_config annotation should be present"
    );

    let config = config.unwrap();
    assert_eq!(config.file_refs.len(), 1);
    assert_eq!(config.file_refs[0].specifier, "./setup.ts");
}

#[test]
fn vitest_config_collector_ts_config_empty_object_stores_annotation_with_defaults() {
    let source = "export default {};";
    let (annotations, diagnostics) = collect_ts(source, "vitest.config.js");

    assert!(diagnostics.is_empty());

    let config: Option<VitestConfig> =
        annotations.get(&soll_facts::custom::vitest_config::VITEST_CONFIG);
    assert!(
        config.is_some(),
        "vitest_config annotation should be present even for empty config"
    );

    let config = config.unwrap();
    assert!(config.file_refs.is_empty());
    // Default include should be present
    assert!(!config.include.is_empty());
}

#[test]
fn vitest_config_collector_ts_config_skipped_key_emits_diagnostic() {
    let source = r#"
export default {
  test: {
    setupFiles: [`${process.env.DIR}/setup.js`],
  },
};
"#;
    let (annotations, diagnostics) = collect_ts(source, "vitest.config.ts");

    let config: Option<VitestConfig> =
        annotations.get(&soll_facts::custom::vitest_config::VITEST_CONFIG);
    assert!(config.is_some());
    let config = config.unwrap();
    assert_eq!(config.skipped.len(), 1);

    assert_eq!(
        diagnostics.len(),
        1,
        "one diagnostic per skipped key expected"
    );
}

#[test]
fn vitest_config_collector_ts_config_unreadable_project_entries_emit_diagnostics() {
    let source = r#"
export default {
  test: {
    projects: ['packages/*', ...shared, { test: { include: ['app/**/*.check.ts'] } }],
  },
};
"#;
    let (annotations, diagnostics) = collect_ts(source, "vitest.config.ts");

    let config: VitestConfig = annotations
        .get(&soll_facts::custom::vitest_config::VITEST_CONFIG)
        .expect("vitest_config annotation");
    assert_eq!(
        config.projects.len(),
        3,
        "each unreadable entry falls back to one default project"
    );

    let messages: Vec<&str> = diagnostics
        .diagnostics()
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(messages.len(), 2, "one diagnostic per unreadable entry");
    assert!(messages.iter().all(|m| m.contains("'projects'")));
}

// ---------------------------------------------------------------------------
// Section 5: vitest.workspace.* (JS/TS) stores vitest_workspace annotation
// ---------------------------------------------------------------------------

#[test]
fn vitest_config_collector_ts_workspace_stores_vitest_workspace_annotation() {
    let source = r#"
export default ["packages/*", "apps/*"];
"#;
    let (annotations, diagnostics) = collect_ts(source, "vitest.workspace.ts");

    assert!(diagnostics.is_empty());

    let workspace: Option<VitestWorkspace> =
        annotations.get(&soll_facts::custom::vitest_config::VITEST_WORKSPACE);
    assert!(
        workspace.is_some(),
        "vitest_workspace annotation should be present"
    );

    let workspace = workspace.unwrap();
    assert_eq!(workspace.project_globs.len(), 2);
    assert!(workspace.project_globs.contains(&"packages/*".to_owned()));
    assert!(workspace.project_globs.contains(&"apps/*".to_owned()));
}

// ---------------------------------------------------------------------------
// Section 6: vitest.workspace.json stores vitest_workspace annotation
// ---------------------------------------------------------------------------

#[test]
fn vitest_config_collector_json_workspace_stores_vitest_workspace_annotation() {
    let json = r#"["packages/*", "apps/*"]"#;
    let (annotations, diagnostics) = collect_json(json, "vitest.workspace.json");

    assert!(diagnostics.is_empty());

    let workspace: Option<VitestWorkspace> =
        annotations.get(&soll_facts::custom::vitest_config::VITEST_WORKSPACE);
    assert!(
        workspace.is_some(),
        "vitest_workspace annotation should be present"
    );

    let workspace = workspace.unwrap();
    assert_eq!(workspace.project_globs.len(), 2);
    assert!(workspace.project_globs.contains(&"packages/*".to_owned()));
    assert!(workspace.project_globs.contains(&"apps/*".to_owned()));
}

// ---------------------------------------------------------------------------
// Section 7: Non-matching AST context returns empty output
// ---------------------------------------------------------------------------

#[test]
fn vitest_config_collector_kotlin_ast_context_returns_empty_output() {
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
        &VitestConfigCollector::new(),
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
fn vitest_config_collector_with_defaults_includes_vitest_config_collector() {
    let registry = FactCollectorRegistry::new().with_defaults();
    let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
    assert!(
        names.contains(&"VitestConfig"),
        "with_defaults() should register VitestConfigCollector; found: {:?}",
        names
    );
}

#[test]
fn vitest_config_collector_registry_needs_data_file_parse_for_vitest_workspace_json() {
    let registry = FactCollectorRegistry::new().with_defaults();
    assert!(
        registry.needs_data_file_parse(&rel_path("vitest.workspace.json")),
        "defaults registry should need data file parse for vitest.workspace.json"
    );
    assert!(
        !registry.needs_data_file_parse(&rel_path("vitest.config.json")),
        "defaults registry should not need data file parse for vitest.config.json"
    );
}
