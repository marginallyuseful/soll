/// Tests for test-case-related behavior of parse_typescript.
///
/// As of FC-005, `parse_typescript` no longer extracts test cases — that
/// responsibility belongs to `TestCaseCollector` in the facts crate. These
/// tests verify that `parse_typescript` always returns an empty `test_cases`
/// field, and that imports and exports still work correctly in files that
/// happen to contain test framework calls.
use filescope_core::{DiagnosticBag, FileId, Interner};
use filescope_parser::parse_typescript;

fn parse(source: &str) -> (filescope_parser::ParsedFile, Interner, DiagnosticBag) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("test.test.ts"));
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

/// Verifies that parse_typescript never populates test_cases — that
/// responsibility is handled by TestCaseCollector (FC-005).
#[test]
fn test_case_describe_block() {
    let source = r#"
import { PLogger } from '@scope/logger';
describe('Logger tests', () => {
    const logger = new PLogger();
});
"#;
    let (parsed, _, _) = parse(source);
    assert!(
        parsed.test_cases.is_empty(),
        "parse_typescript must not extract test cases; use TestCaseCollector"
    );
}

/// Verifies that parse_typescript never populates test_cases for `it` calls.
#[test]
fn test_case_it_block() {
    let source = r#"
import { PLogger } from '@scope/logger';
it('logs messages', () => {
    const logger = new PLogger();
    logger.info('hello');
});
"#;
    let (parsed, _, _) = parse(source);
    assert!(
        parsed.test_cases.is_empty(),
        "parse_typescript must not extract test cases"
    );
}

/// Verifies that parse_typescript still correctly extracts imports from test files.
#[test]
fn test_case_test_block() {
    let source = r#"
import { PLogger } from '@scope/logger';
test('creates logger', () => {
    const logger = new PLogger();
});
"#;
    let (parsed, interner, _) = parse(source);
    assert!(
        parsed.test_cases.is_empty(),
        "parse_typescript must not extract test cases"
    );
    // Imports should still be extracted correctly.
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        interner.resolve(parsed.imports[0].specifier.0),
        "@scope/logger"
    );
}

/// Verifies that parse_typescript returns empty test_cases even with multiple
/// test blocks (symbol tracking is now delegated to TestCaseCollector).
#[test]
fn test_case_symbol_usage_tracked() {
    let source = r#"
import { PLogger } from '@scope/logger';
import { createEnvConfig } from '@scope/env-config';
it('logs messages', () => {
    const logger = new PLogger();
    logger.info('hello');
});
it('creates config', () => {
    const config = createEnvConfig();
});
"#;
    let (parsed, _, _) = parse(source);
    assert!(
        parsed.test_cases.is_empty(),
        "parse_typescript must not extract test cases"
    );
    // Both imports should still be present.
    assert_eq!(parsed.imports.len(), 2);
}

/// Verifies that parse_typescript returns empty test_cases when there are no
/// test framework calls (unchanged behavior).
#[test]
fn test_case_no_test_blocks_returns_empty() {
    let source = r#"
import { foo } from './module';
export const bar = foo();
"#;
    let (parsed, _, _) = parse(source);
    assert!(parsed.test_cases.is_empty());
}

/// Verifies that parse_typescript returns empty test_cases for nested
/// describe/it patterns (extraction is delegated to TestCaseCollector).
#[test]
fn test_case_nested_describe_and_it() {
    let source = r#"
import { PLogger } from '@scope/logger';
describe('Logger', () => {
    it('logs info', () => {
        const l = new PLogger();
    });
    it('logs error', () => {
        console.log('no logger here');
    });
});
"#;
    let (parsed, _, _) = parse(source);
    assert!(
        parsed.test_cases.is_empty(),
        "parse_typescript must not extract test cases; use TestCaseCollector"
    );
    // Import should still be present.
    assert_eq!(parsed.imports.len(), 1);
}
