//! Tests for `BunMockCollector`.
//!
//! A `mock.module()` call gives no import action: a collector never removes a
//! static import edge.

use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::category::Language;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::bun_mock::BunMockCollector;
use soll_facts::custom::traits::{AstContext, AstRequirement, CollectorContext, FactCollector};
use soll_parser::types::ImportRecord;

/// Helper: parse TypeScript source into an oxc `Program`.
fn parse_source<'a>(
    allocator: &'a Allocator,
    source: &'a str,
    is_tsx: bool,
) -> oxc_ast::ast::Program<'a> {
    let source_type = if is_tsx {
        SourceType::tsx()
    } else {
        SourceType::ts()
    };
    Parser::new(allocator, source, source_type).parse().program
}

fn make_context<'a>(
    program: &'a oxc_ast::ast::Program<'a>,
    source: &'a str,
    path: &'a RootRelativePath,
    file_id: FileId,
    is_tsx: bool,
    imports: &'a [ImportRecord],
) -> CollectorContext<'a> {
    CollectorContext {
        ast: AstContext::TypeScript { program, is_tsx },
        source,
        path,
        file_id,
        imports,
    }
}

fn file_id() -> FileId {
    FileId::new(InternId(0))
}

fn rel_path() -> RootRelativePath {
    RootRelativePath::from_forward_slash("src/test.ts")
}

// ── Trait metadata ──────────────────────────────────────────────────────────

#[test]
fn name_returns_bun_mock() {
    assert_eq!(BunMockCollector::new().name(), "BunMock");
}

#[test]
fn languages_includes_all_js_ts_variants() {
    let collector = BunMockCollector::new();
    let langs = collector.languages();
    assert!(langs.contains(&Language::TypeScript));
    assert!(langs.contains(&Language::TypeScriptReact));
    assert!(langs.contains(&Language::JavaScript));
    assert!(langs.contains(&Language::JavaScriptReact));
    assert_eq!(langs.len(), 4);
}

#[test]
fn ast_requirement_is_none() {
    assert_eq!(
        BunMockCollector::new().ast_requirement(),
        AstRequirement::None
    );
}

#[test]
fn file_filter_is_none() {
    assert!(BunMockCollector::new().file_filter().is_none());
}

// ── mock.module() with explicit import from "bun:test" ──────────────────────

#[test]
fn mock_module_with_explicit_import_gives_no_action() {
    let source = r#"
import { mock } from "bun:test";
mock.module("./db", () => ({ query: () => [] }));
"#;
    let alloc = Allocator::default();
    let program = parse_source(&alloc, source, false);
    let path = rel_path();
    let ctx = make_context(&program, source, &path, file_id(), false, &[]);
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();

    let output = BunMockCollector::new().collect(&ctx, &mut interner, &mut diag);
    assert!(output.import_actions.is_empty());
}

// ── mock.module() as global (no import) ─────────────────────────────────────

#[test]
fn mock_module_as_global_gives_no_action() {
    let source = r#"mock.module("./utils", () => ({}));"#;
    let alloc = Allocator::default();
    let program = parse_source(&alloc, source, false);
    let path = rel_path();
    let ctx = make_context(&program, source, &path, file_id(), false, &[]);
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();

    let output = BunMockCollector::new().collect(&ctx, &mut interner, &mut diag);
    assert!(output.import_actions.is_empty());
}

// ── mock.module() inside describe block ─────────────────────────────────────

#[test]
fn mock_module_inside_describe_gives_no_action() {
    let source = r#"
describe("db tests", () => {
    mock.module("./db", () => ({ connect: () => null }));

    it("should connect", () => {
        // test body
    });
});
"#;
    let alloc = Allocator::default();
    let program = parse_source(&alloc, source, false);
    let path = rel_path();
    let ctx = make_context(&program, source, &path, file_id(), false, &[]);
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();

    let output = BunMockCollector::new().collect(&ctx, &mut interner, &mut diag);
    assert!(output.import_actions.is_empty());
}

#[test]
fn mock_module_then_mock_restore_gives_no_action() {
    let source = r#"
mock.module("./db", () => ({}));
mock.restore();
"#;
    let alloc = Allocator::default();
    let program = parse_source(&alloc, source, false);
    let path = rel_path();
    let ctx = make_context(&program, source, &path, file_id(), false, &[]);
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();

    let output = BunMockCollector::new().collect(&ctx, &mut interner, &mut diag);
    assert!(output.import_actions.is_empty());
}

// ── No actions when no mock calls ───────────────────────────────────────────

#[test]
fn no_actions_when_no_mock_calls() {
    let source = r#"
import { describe, it, expect } from "bun:test";
describe("suite", () => {
    it("works", () => { expect(1).toBe(1); });
});
"#;
    let alloc = Allocator::default();
    let program = parse_source(&alloc, source, false);
    let path = rel_path();
    let ctx = make_context(&program, source, &path, file_id(), false, &[]);
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();

    let output = BunMockCollector::new().collect(&ctx, &mut interner, &mut diag);
    assert!(output.import_actions.is_empty());
}

// ── Ignores non-module member calls ─────────────────────────────────────────

#[test]
fn ignores_non_module_member_calls() {
    let source = r#"
mock.fn();
mock.implementation(() => 42);
mock.restore();
"#;
    let alloc = Allocator::default();
    let program = parse_source(&alloc, source, false);
    let path = rel_path();
    let ctx = make_context(&program, source, &path, file_id(), false, &[]);
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();

    let output = BunMockCollector::new().collect(&ctx, &mut interner, &mut diag);
    assert!(output.import_actions.is_empty());
}

// ── Multiple mock.module() calls ────────────────────────────────────────────

#[test]
fn several_mock_module_calls_give_no_action() {
    let source = r#"
mock.module("./db", () => ({}));
mock.module("../auth", () => ({}));
mock.module("@scope/lib", () => ({}));
"#;
    let alloc = Allocator::default();
    let program = parse_source(&alloc, source, false);
    let path = rel_path();
    let ctx = make_context(&program, source, &path, file_id(), false, &[]);
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();

    let output = BunMockCollector::new().collect(&ctx, &mut interner, &mut diag);
    assert!(output.import_actions.is_empty());
}

// ── Non-string specifier is skipped ─────────────────────────────────────────

#[test]
fn skips_non_string_specifier() {
    let source = r#"mock.module(dynamicVar, () => ({}));"#;
    let alloc = Allocator::default();
    let program = parse_source(&alloc, source, false);
    let path = rel_path();
    let ctx = make_context(&program, source, &path, file_id(), false, &[]);
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();

    let output = BunMockCollector::new().collect(&ctx, &mut interner, &mut diag);
    assert!(output.import_actions.is_empty());
}
