use filescope_core::{DiagnosticBag, ErrorCode, FileId, Interner};
use filescope_parser::parse_typescript;

fn parse_tsx(source: &str) -> (filescope_parser::ParsedFile, Interner, DiagnosticBag) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("test.tsx"));
    let parsed = parse_typescript(
        source,
        file_id,
        true,
        false,
        &mut interner,
        &mut diagnostics,
    );
    (parsed, interner, diagnostics)
}

fn parse_ts(source: &str) -> (filescope_parser::ParsedFile, Interner, DiagnosticBag) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("test.ts"));
    let parsed = parse_typescript(
        source,
        file_id,
        false,
        false,
        &mut interner,
        &mut diagnostics,
    );
    (parsed, interner, diagnostics)
}

// --- Grammar selection tests ---

#[test]
fn tsx_grammar_loads_and_parses_jsx() {
    let source = r#"
        const App = () => <div>Hello</div>;
    "#;
    let (_parsed, _interner, diagnostics) = parse_tsx(source);
    assert!(
        diagnostics.diagnostics().is_empty(),
        "TSX grammar should parse JSX without errors, got: {:?}",
        diagnostics.diagnostics()
    );
}

#[test]
fn tsx_grammar_self_closing_jsx() {
    let source = r#"
        const Icon = () => <Component prop="value" />;
    "#;
    let (_parsed, _interner, diagnostics) = parse_tsx(source);
    assert!(
        diagnostics.diagnostics().is_empty(),
        "TSX grammar should parse self-closing JSX, got: {:?}",
        diagnostics.diagnostics()
    );
}

#[test]
fn tsx_jsx_element_fails_with_ts_grammar() {
    let source = r#"
        const App = () => <div>Hello</div>;
    "#;
    let (_parsed, _interner, diagnostics) = parse_ts(source);
    let parse_errors: Vec<_> = diagnostics
        .diagnostics()
        .iter()
        .filter(|d| d.code == ErrorCode::ParseError)
        .collect();
    assert!(
        !parse_errors.is_empty(),
        "TS grammar should produce parse errors on JSX syntax"
    );
}

// --- Import extraction in TSX files ---

#[test]
fn tsx_imports_extracted_from_jsx_file() {
    let source = r#"
        import React from 'react';
        import { useState } from 'react';
        const App = () => <div>{useState(0)}</div>;
    "#;
    let (parsed, interner, diagnostics) = parse_tsx(source);
    assert!(
        diagnostics.diagnostics().is_empty(),
        "should parse without errors: {:?}",
        diagnostics.diagnostics()
    );
    assert_eq!(parsed.imports.len(), 2);

    let specifiers: Vec<&str> = parsed
        .imports
        .iter()
        .map(|imp| interner.resolve(imp.specifier.0))
        .collect();
    assert!(specifiers.contains(&"react"));
}

#[test]
fn tsx_type_imports_in_jsx_file() {
    let source = r#"
        import type { FC } from 'react';
        import { useState } from 'react';
        const App: FC = () => <div />;
    "#;
    let (parsed, _interner, diagnostics) = parse_tsx(source);
    assert!(
        diagnostics.diagnostics().is_empty(),
        "should parse without errors: {:?}",
        diagnostics.diagnostics()
    );
    assert_eq!(parsed.imports.len(), 2);

    let type_only_count = parsed.imports.iter().filter(|i| i.is_type_only).count();
    assert_eq!(type_only_count, 1, "exactly one import should be type-only");
}

#[test]
fn tsx_dynamic_import_in_jsx_file() {
    let source = r#"
        const LazyComp = () => {
            const mod = import('./heavy');
            return <div />;
        };
    "#;
    let (parsed, interner, diagnostics) = parse_tsx(source);
    assert!(
        diagnostics.diagnostics().is_empty(),
        "should parse without errors: {:?}",
        diagnostics.diagnostics()
    );
    assert_eq!(parsed.dynamic_imports.len(), 1);
    assert_eq!(
        interner.resolve(parsed.dynamic_imports[0].specifier.0),
        "./heavy"
    );
}

// --- Export extraction in TSX files ---

#[test]
fn tsx_default_export_component_extracted() {
    let source = r#"
        export default function App() {
            return <div>Hello</div>;
        }
    "#;
    let (parsed, _interner, diagnostics) = parse_tsx(source);
    assert!(
        diagnostics.diagnostics().is_empty(),
        "should parse without errors: {:?}",
        diagnostics.diagnostics()
    );
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(
        parsed.exports[0].kind,
        filescope_parser::ExportKind::Default
    );
}

#[test]
fn tsx_named_export_component_extracted() {
    let source = r#"
        export const Button = () => <button>Click</button>;
    "#;
    let (parsed, interner, diagnostics) = parse_tsx(source);
    assert!(
        diagnostics.diagnostics().is_empty(),
        "should parse without errors: {:?}",
        diagnostics.diagnostics()
    );
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(parsed.exports[0].names.len(), 1);
    assert_eq!(
        interner.resolve(parsed.exports[0].names[0].exported.0),
        "Button"
    );
}
