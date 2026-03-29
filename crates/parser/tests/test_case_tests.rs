use filescope_core::{DiagnosticBag, FileId, Interner};
use filescope_parser::parse_typescript;
use filescope_parser::types::TestCaseKind;

fn parse(source: &str) -> (filescope_parser::ParsedFile, Interner, DiagnosticBag) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("test.test.ts"));
    let parsed = parse_typescript(source, file_id, false, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

#[test]
fn test_case_describe_block() {
    let source = r#"
import { PLogger } from '@scope/logger';
describe('Logger tests', () => {
    const logger = new PLogger();
});
"#;
    let (parsed, _, _) = parse(source);
    let describes: Vec<_> = parsed
        .test_cases
        .iter()
        .filter(|t| t.kind == TestCaseKind::Describe)
        .collect();
    assert_eq!(describes.len(), 1);
    assert_eq!(describes[0].name, "Logger tests");
}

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
    let its: Vec<_> = parsed
        .test_cases
        .iter()
        .filter(|t| t.kind == TestCaseKind::It)
        .collect();
    assert_eq!(its.len(), 1);
    assert_eq!(its[0].name, "logs messages");
}

#[test]
fn test_case_test_block() {
    let source = r#"
import { PLogger } from '@scope/logger';
test('creates logger', () => {
    const logger = new PLogger();
});
"#;
    let (parsed, _, _) = parse(source);
    let tests: Vec<_> = parsed
        .test_cases
        .iter()
        .filter(|t| t.kind == TestCaseKind::Test)
        .collect();
    assert_eq!(tests.len(), 1);
    assert_eq!(tests[0].name, "creates logger");
}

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
    let (parsed, interner, _) = parse(source);
    assert_eq!(parsed.test_cases.len(), 2);

    let log_test = &parsed.test_cases[0];
    assert_eq!(log_test.name, "logs messages");
    let symbols: Vec<_> = log_test
        .symbols_used
        .iter()
        .map(|s| s.resolve(&interner))
        .collect();
    assert!(symbols.contains(&"PLogger"));
    assert!(!symbols.contains(&"createEnvConfig"));

    let config_test = &parsed.test_cases[1];
    assert_eq!(config_test.name, "creates config");
    let symbols: Vec<_> = config_test
        .symbols_used
        .iter()
        .map(|s| s.resolve(&interner))
        .collect();
    assert!(symbols.contains(&"createEnvConfig"));
    assert!(!symbols.contains(&"PLogger"));
}

#[test]
fn test_case_no_test_blocks_returns_empty() {
    let source = r#"
import { foo } from './module';
export const bar = foo();
"#;
    let (parsed, _, _) = parse(source);
    assert!(parsed.test_cases.is_empty());
}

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
    let (parsed, interner, _) = parse(source);
    assert!(parsed.test_cases.len() >= 3); // 1 describe + 2 its

    let its: Vec<_> = parsed
        .test_cases
        .iter()
        .filter(|t| t.kind == TestCaseKind::It)
        .collect();
    assert_eq!(its.len(), 2);

    let logs_info = its.iter().find(|t| t.name == "logs info").unwrap();
    let symbols: Vec<_> = logs_info
        .symbols_used
        .iter()
        .map(|s| s.resolve(&interner))
        .collect();
    assert!(symbols.contains(&"PLogger"));

    let logs_error = its.iter().find(|t| t.name == "logs error").unwrap();
    let symbols: Vec<_> = logs_error
        .symbols_used
        .iter()
        .map(|s| s.resolve(&interner))
        .collect();
    assert!(!symbols.contains(&"PLogger"));
}
