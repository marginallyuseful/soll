//! Tests for `BunMockCollector` — detects `mock.module()` calls from Bun's test runner.
//!
//! Covers trait metadata, mock detection with and without explicit imports,
//! nested scopes, `mock.restore()` semantics, and edge cases.

use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::category::Language;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, ModuleSpecifier, RootRelativePath};
use soll_facts::custom::bun_mock::BunMockCollector;
use soll_facts::custom::traits::{
    AstContext, AstRequirement, CollectorContext, FactCollector, ImportAction,
};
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
fn ast_requirement_is_full_ast() {
    assert_eq!(
        BunMockCollector::new().ast_requirement(),
        AstRequirement::FullAst
    );
}

#[test]
fn file_filter_is_none() {
    assert!(BunMockCollector::new().file_filter().is_none());
}

// ── mock.module() with explicit import from "bun:test" ──────────────────────

#[test]
fn detects_mock_module_with_explicit_import() {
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
    assert_eq!(output.import_actions.len(), 1);

    let spec = ModuleSpecifier::new(interner.intern("./db"));
    assert!(matches!(
        output.import_actions.get(&spec),
        Some(ImportAction::Remove)
    ));
}

// ── mock.module() as global (no import) ─────────────────────────────────────

#[test]
fn detects_mock_module_as_global() {
    let source = r#"mock.module("./utils", () => ({}));"#;
    let alloc = Allocator::default();
    let program = parse_source(&alloc, source, false);
    let path = rel_path();
    let ctx = make_context(&program, source, &path, file_id(), false, &[]);
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();

    let output = BunMockCollector::new().collect(&ctx, &mut interner, &mut diag);
    assert_eq!(output.import_actions.len(), 1);

    let spec = ModuleSpecifier::new(interner.intern("./utils"));
    assert!(matches!(
        output.import_actions.get(&spec),
        Some(ImportAction::Remove)
    ));
}

// ── mock.module() inside describe block ─────────────────────────────────────

#[test]
fn detects_mock_module_inside_describe() {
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
    assert_eq!(output.import_actions.len(), 1);

    let spec = ModuleSpecifier::new(interner.intern("./db"));
    assert!(matches!(
        output.import_actions.get(&spec),
        Some(ImportAction::Remove)
    ));
}

// ── mock.restore() does NOT cancel mock actions ─────────────────────────────

#[test]
fn mock_restore_does_not_cancel_mock_actions() {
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
    assert_eq!(output.import_actions.len(), 1);

    let spec = ModuleSpecifier::new(interner.intern("./db"));
    assert!(matches!(
        output.import_actions.get(&spec),
        Some(ImportAction::Remove)
    ));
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
fn detects_multiple_mock_module_calls() {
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
    assert_eq!(output.import_actions.len(), 3);

    let spec1 = ModuleSpecifier::new(interner.intern("./db"));
    let spec2 = ModuleSpecifier::new(interner.intern("../auth"));
    let spec3 = ModuleSpecifier::new(interner.intern("@scope/lib"));
    assert!(matches!(
        output.import_actions.get(&spec1),
        Some(ImportAction::Remove)
    ));
    assert!(matches!(
        output.import_actions.get(&spec2),
        Some(ImportAction::Remove)
    ));
    assert!(matches!(
        output.import_actions.get(&spec3),
        Some(ImportAction::Remove)
    ));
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
