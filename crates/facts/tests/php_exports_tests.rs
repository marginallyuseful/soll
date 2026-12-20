//! Tests for `PhpExportCollector` — PHP top-level declaration extraction.
//!
//! Each test directly constructs a [`CollectorContext`] with PHP source in the
//! `source` field. The `ast` field contains a TypeScript OXC program parsed
//! from an empty string (a placeholder), which the PHP collector ignores — it
//! parses the raw source via php-rs-parser instead.
mod common;

use common::collect_for_test;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::php_exports::{PhpDeclaration, PhpDeclarationKind, PhpExportCollector};
use soll_facts::custom::traits::{AstContext, AstRequirement, CollectorContext, FactCollector};
use soll_parser::types::ImportRecord;

fn php_path() -> RootRelativePath {
    RootRelativePath::from_forward_slash("src/Service.php")
}

fn run_collector(source: &str) -> soll_facts::custom::traits::CollectorOutput {
    let collector = PhpExportCollector::new();
    let alloc = Allocator::default();
    let program = Parser::new(&alloc, "", SourceType::ts()).parse().program;
    let path = php_path();
    let ctx = CollectorContext {
        ast: AstContext::TypeScript {
            program: &program,
            is_tsx: false,
        },
        source,
        path: &path,
        file_id: FileId::new(InternId(0)),
        imports: &[] as &[ImportRecord],
    };
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    collect_for_test(&collector, &ctx, &mut interner, &mut diagnostics)
}

fn get_declarations(source: &str) -> Vec<PhpDeclaration> {
    let output = run_collector(source);
    output
        .annotations
        .get(&soll_facts::custom::php_exports::PHP_DECLARATIONS)
        .unwrap_or_default()
}

// ── PHP-006: PhpExportCollector ──────────────────────────────────────────────

/// Class declarations produce a PhpDeclaration with kind Class.
#[test]
fn extracts_class_declaration() {
    let decls = get_declarations("<?php\nclass UserService {}");
    assert!(
        decls
            .iter()
            .any(|d| d.name == "UserService" && d.kind == PhpDeclarationKind::Class),
        "expected class UserService, got: {decls:?}"
    );
}

/// Interface declarations produce a PhpDeclaration with kind Interface.
#[test]
fn extracts_interface_declaration() {
    let decls = get_declarations("<?php\ninterface Repository {}");
    assert!(
        decls
            .iter()
            .any(|d| d.name == "Repository" && d.kind == PhpDeclarationKind::Interface),
        "expected interface Repository, got: {decls:?}"
    );
}

/// Trait declarations produce a PhpDeclaration with kind Trait.
#[test]
fn extracts_trait_declaration() {
    let decls = get_declarations("<?php\ntrait HasUuid {}");
    assert!(
        decls
            .iter()
            .any(|d| d.name == "HasUuid" && d.kind == PhpDeclarationKind::Trait),
        "expected trait HasUuid, got: {decls:?}"
    );
}

/// Backed enum declarations produce a PhpDeclaration with kind Enum.
#[test]
fn extracts_enum_declaration() {
    let decls = get_declarations("<?php\nenum Status: string { case Active = 'active'; }");
    assert!(
        decls
            .iter()
            .any(|d| d.name == "Status" && d.kind == PhpDeclarationKind::Enum),
        "expected enum Status, got: {decls:?}"
    );
}

/// Top-level function declarations produce a PhpDeclaration with kind Function.
#[test]
fn extracts_function_declaration() {
    let decls =
        get_declarations("<?php\nfunction formatDate(string $date): string { return $date; }");
    assert!(
        decls
            .iter()
            .any(|d| d.name == "formatDate" && d.kind == PhpDeclarationKind::Function),
        "expected function formatDate, got: {decls:?}"
    );
}

/// Top-level const declarations produce a PhpDeclaration with kind Constant.
#[test]
fn extracts_constant_declaration() {
    let decls = get_declarations("<?php\nconst VERSION = '1.0';");
    assert!(
        decls
            .iter()
            .any(|d| d.name == "VERSION" && d.kind == PhpDeclarationKind::Constant),
        "expected constant VERSION, got: {decls:?}"
    );
}

/// Multiple top-level declarations are all captured.
#[test]
fn extracts_multiple_declarations() {
    let source = r#"<?php
class Controller {}
interface Service {}
trait Loggable {}
enum Color { case Red; }
function helper() {}
const APP_NAME = 'MyApp';
"#;
    let decls = get_declarations(source);
    assert!(
        decls
            .iter()
            .any(|d| d.name == "Controller" && d.kind == PhpDeclarationKind::Class),
        "missing Controller"
    );
    assert!(
        decls
            .iter()
            .any(|d| d.name == "Service" && d.kind == PhpDeclarationKind::Interface),
        "missing Service"
    );
    assert!(
        decls
            .iter()
            .any(|d| d.name == "Loggable" && d.kind == PhpDeclarationKind::Trait),
        "missing Loggable"
    );
    assert!(
        decls
            .iter()
            .any(|d| d.name == "Color" && d.kind == PhpDeclarationKind::Enum),
        "missing Color"
    );
    assert!(
        decls
            .iter()
            .any(|d| d.name == "helper" && d.kind == PhpDeclarationKind::Function),
        "missing helper"
    );
    assert!(
        decls
            .iter()
            .any(|d| d.name == "APP_NAME" && d.kind == PhpDeclarationKind::Constant),
        "missing APP_NAME"
    );
}

/// An empty PHP file produces an empty declarations vec (not missing key).
#[test]
fn empty_php_file_produces_empty_declarations() {
    let output = run_collector("<?php\n");
    let decls = output
        .annotations
        .get(&soll_facts::custom::php_exports::PHP_DECLARATIONS)
        .expect("php.declarations annotation must be present even for empty files");
    assert!(
        decls.is_empty(),
        "expected empty declarations, got: {decls:?}"
    );
}

/// Collector metadata: name, languages, ast_requirement.
#[test]
fn collector_metadata() {
    let collector = PhpExportCollector::new();
    assert_eq!(collector.name(), "PhpExport");
    assert_eq!(collector.languages(), &[soll_core::category::Language::Php]);
    assert_eq!(collector.ast_requirement(), AstRequirement::FullAst);
}

/// file_filter returns Some containing a glob that matches *.php files.
#[test]
fn file_filter_matches_php_files() {
    let collector = PhpExportCollector::new();
    let filter = collector
        .file_filter()
        .expect("file_filter must return Some for PhpExportCollector");
    let php_path = RootRelativePath::from_forward_slash("src/UserService.php");
    let ts_path = RootRelativePath::from_forward_slash("src/index.ts");
    assert!(filter.matches(&php_path), "filter must match *.php paths");
    assert!(!filter.matches(&ts_path), "filter must not match .ts paths");
}
