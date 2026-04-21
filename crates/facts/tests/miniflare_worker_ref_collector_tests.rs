//! Tests for `MiniflareWorkerRefCollector`.
//!
//! Validates detection of `new Miniflare(...)` constructor calls and extraction
//! of wrangler config paths via two strategies:
//! 1. Scanning string literals for `wrangler build -c <config>` commands.
//! 2. Scanning for `@soll-wrangler-config <path>` comment directives.

use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, ErrorCode, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::miniflare_worker_ref::{MiniflareWorkerRef, MiniflareWorkerRefCollector};
use soll_facts::custom::traits::{AstContext, AstRequirement, CollectorContext, FactCollector};
use soll_parser::types::ImportRecord;

// ---------------------------------------------------------------------------
// Test helpers
// ---------------------------------------------------------------------------

/// Parses TypeScript source and returns an owned `Program` in the given allocator.
fn parse_ts<'a>(allocator: &'a Allocator, source: &'a str) -> oxc_ast::ast::Program<'a> {
    let ret = Parser::new(allocator, source, SourceType::ts()).parse();
    ret.program
}

/// Builds a `CollectorContext` wrapping a parsed program.
fn make_ctx<'a>(
    program: &'a oxc_ast::ast::Program<'a>,
    source: &'a str,
    path: &'a RootRelativePath,
    file_id: FileId,
) -> CollectorContext<'a> {
    CollectorContext {
        ast: AstContext::TypeScript {
            program,
            is_tsx: false,
        },
        source,
        path,
        file_id,
        imports: &[] as &[ImportRecord],
    }
}

fn file_id() -> FileId {
    FileId::new(InternId(0))
}

fn rel_path(s: &str) -> RootRelativePath {
    RootRelativePath::from_forward_slash(s)
}

/// Runs the collector over `source` and returns the annotations and diagnostics.
fn collect(source: &str) -> (Vec<MiniflareWorkerRef>, DiagnosticBag) {
    collect_with_path(source, "src/worker.test.ts")
}

/// Runs the collector over `source` at a given file path.
fn collect_with_path(source: &str, path_str: &str) -> (Vec<MiniflareWorkerRef>, DiagnosticBag) {
    let alloc = Allocator::default();
    let program = parse_ts(&alloc, source);
    let path = rel_path(path_str);
    let ctx = make_ctx(&program, source, &path, file_id());
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let output = MiniflareWorkerRefCollector::new().collect(&ctx, &mut interner, &mut diagnostics);
    let refs: Vec<MiniflareWorkerRef> = output
        .annotations
        .get("miniflare_worker_refs")
        .unwrap_or_default();
    (refs, diagnostics)
}

// ---------------------------------------------------------------------------
// Section 1: Trait metadata
// ---------------------------------------------------------------------------

#[test]
fn collector_name_is_miniflare_worker_ref() {
    assert_eq!(
        MiniflareWorkerRefCollector::new().name(),
        "MiniflareWorkerRef"
    );
}

#[test]
fn collector_languages_includes_ts_js_tsx_jsx() {
    use soll_core::category::Language;
    let collector = MiniflareWorkerRefCollector::new();
    let langs = collector.languages();
    assert!(langs.contains(&Language::TypeScript));
    assert!(langs.contains(&Language::JavaScript));
    assert!(langs.contains(&Language::TypeScriptReact));
    assert!(langs.contains(&Language::JavaScriptReact));
    assert_eq!(langs.len(), 4);
}

#[test]
fn collector_ast_requirement_is_full_ast() {
    assert_eq!(
        MiniflareWorkerRefCollector::new().ast_requirement(),
        AstRequirement::FullAst
    );
}

#[test]
fn collector_file_filter_matches_test_patterns() {
    let collector = MiniflareWorkerRefCollector::new();
    let filter = collector.file_filter().expect("file_filter should be Some");

    // Should match test/spec patterns
    assert!(filter.matches(&rel_path("src/worker.test.ts")));
    assert!(filter.matches(&rel_path("src/worker.spec.ts")));
    assert!(filter.matches(&rel_path("src/worker.test.js")));
    assert!(filter.matches(&rel_path("src/worker.spec.js")));
    assert!(filter.matches(&rel_path("src/worker.test.mts")));
    assert!(filter.matches(&rel_path("src/worker.spec.mjs")));
    assert!(filter.matches(&rel_path("test/integration/worker.ts")));
    assert!(filter.matches(&rel_path("tests/integration/worker.ts")));

    // Should NOT match non-test files
    assert!(!filter.matches(&rel_path("src/worker.ts")));
    assert!(!filter.matches(&rel_path("src/index.ts")));
}

#[test]
fn collector_data_file_filter_is_none() {
    assert!(
        MiniflareWorkerRefCollector::new()
            .data_file_filter()
            .is_none(),
        "MiniflareWorkerRefCollector should not have a data file filter"
    );
}

// ---------------------------------------------------------------------------
// Section 2: Build command extraction (Strategy 1)
// ---------------------------------------------------------------------------

#[test]
fn build_command_with_dash_c_flag_extracts_config() {
    let source = r#"
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
const cmd = "wrangler build -c wrangler-build.json";
"#;
    let (refs, diagnostics) = collect(source);
    assert!(diagnostics.is_empty(), "no diagnostics expected");
    assert_eq!(refs.len(), 1);
    assert_eq!(
        refs[0].wrangler_config_path.as_deref(),
        Some("wrangler-build.json")
    );
}

#[test]
fn build_command_with_long_config_flag_extracts_config() {
    let source = r#"
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
const cmd = "npx wrangler build --config ./wrangler.toml";
"#;
    let (refs, diagnostics) = collect(source);
    assert!(diagnostics.is_empty());
    assert_eq!(refs.len(), 1);
    assert_eq!(
        refs[0].wrangler_config_path.as_deref(),
        Some("./wrangler.toml")
    );
}

#[test]
fn build_command_without_flag_defaults_to_wrangler_toml() {
    let source = r#"
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
const cmd = "wrangler build";
"#;
    let (refs, diagnostics) = collect(source);
    assert!(diagnostics.is_empty());
    assert_eq!(refs.len(), 1);
    assert_eq!(
        refs[0].wrangler_config_path.as_deref(),
        Some("wrangler.toml")
    );
}

#[test]
fn npx_wrangler_build_with_dash_c_extracts_config() {
    let source = r#"
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
const cmd = "npx wrangler build -c custom.toml";
"#;
    let (refs, diagnostics) = collect(source);
    assert!(diagnostics.is_empty());
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].wrangler_config_path.as_deref(), Some("custom.toml"));
}

#[test]
fn deploy_dry_run_with_config_flag_extracts_config() {
    let source = r#"
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
const cmd = "wrangler deploy --dry-run --config my-wrangler.toml";
"#;
    let (refs, diagnostics) = collect(source);
    assert!(diagnostics.is_empty());
    assert_eq!(refs.len(), 1);
    assert_eq!(
        refs[0].wrangler_config_path.as_deref(),
        Some("my-wrangler.toml")
    );
}

// ---------------------------------------------------------------------------
// Section 3: Comment directive extraction (Strategy 2)
// ---------------------------------------------------------------------------

#[test]
fn soll_wrangler_config_directive_before_constructor_extracts_path() {
    let source = r#"
// @soll-wrangler-config wrangler.toml
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
"#;
    let (refs, diagnostics) = collect(source);
    assert!(diagnostics.is_empty());
    assert_eq!(refs.len(), 1);
    assert_eq!(
        refs[0].wrangler_config_path.as_deref(),
        Some("wrangler.toml")
    );
}

#[test]
fn soll_wrangler_config_directive_in_block_comment() {
    let source = r#"
/* @soll-wrangler-config custom/wrangler.json */
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
"#;
    let (refs, diagnostics) = collect(source);
    assert!(diagnostics.is_empty());
    assert_eq!(refs.len(), 1);
    assert_eq!(
        refs[0].wrangler_config_path.as_deref(),
        Some("custom/wrangler.json")
    );
}

// ---------------------------------------------------------------------------
// Section 4: Priority and edge cases
// ---------------------------------------------------------------------------

#[test]
fn build_command_wins_over_directive_when_both_present() {
    let source = r#"
// @soll-wrangler-config from-directive.toml
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
const cmd = "wrangler build -c from-build.json";
"#;
    let (refs, diagnostics) = collect(source);
    assert!(diagnostics.is_empty());
    assert_eq!(refs.len(), 1);
    assert_eq!(
        refs[0].wrangler_config_path.as_deref(),
        Some("from-build.json")
    );
}

#[test]
fn no_miniflare_constructor_produces_no_annotations_no_diagnostic() {
    let source = r#"
const x = 42;
const cmd = "wrangler build -c custom.toml";
"#;
    let (refs, diagnostics) = collect(source);
    assert!(refs.is_empty());
    assert!(diagnostics.is_empty());
}

#[test]
fn miniflare_constructor_without_config_emits_diagnostic() {
    let source = r#"
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
"#;
    let (refs, diagnostics) = collect(source);
    assert_eq!(refs.len(), 1);
    assert!(refs[0].wrangler_config_path.is_none());
    assert_eq!(diagnostics.diagnostics().len(), 1);
    assert_eq!(
        diagnostics.diagnostics()[0].code,
        ErrorCode::MiniflareNoConfig
    );
}

#[test]
fn worker_name_extracted_from_constructor_arg() {
    let source = r#"
const cmd = "wrangler build -c wrangler.toml";
const mf = new Miniflare({
    workers: [{ name: "my-worker", scriptPath: "dist/worker.js" }]
});
"#;
    let (refs, diagnostics) = collect(source);
    assert!(diagnostics.is_empty());
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].name.as_deref(), Some("my-worker"));
}

// ---------------------------------------------------------------------------
// Section 5: MiniflareWorkerRef serde round-trip
// ---------------------------------------------------------------------------

#[test]
fn miniflare_worker_ref_serde_round_trip() {
    let original = MiniflareWorkerRef {
        wrangler_config_path: Some("wrangler.toml".to_owned()),
        name: Some("my-worker".to_owned()),
    };
    let json = serde_json::to_string(&original).unwrap();
    let deserialized: MiniflareWorkerRef = serde_json::from_str(&json).unwrap();
    assert_eq!(
        deserialized.wrangler_config_path,
        original.wrangler_config_path
    );
    assert_eq!(deserialized.name, original.name);
}
