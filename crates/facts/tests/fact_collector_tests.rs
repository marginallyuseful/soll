//! Tests for the FactCollector trait, registry, and all built-in collector implementations.
//!
//! These tests serve as the spec for brief 19 (fact-collector-plugins).
//! Each module maps to a task in the `fact-collectors` plan.

use filescope_core::{DiagnosticBag, FileId, InternId, Interner, RootRelativePath};
use filescope_facts::custom::traits::{CollectorContext, CollectorOutput, FactCollector};
use filescope_parser::types::{DynamicImportRecord, ImportRecord, TestCaseKind, TestCaseRecord};
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;

/// Helper: parse source code and return the Program in an allocator.
/// The caller must keep the allocator alive for the lifetime of the Program.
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
    let ret = Parser::new(allocator, source, source_type).parse();
    ret.program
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
        program,
        source,
        path,
        file_id,
        is_tsx,
        imports,
    }
}

fn file_id() -> FileId {
    FileId::new(InternId(0))
}

fn rel_path() -> RootRelativePath {
    RootRelativePath::from_forward_slash("src/test.ts")
}

// ── FC-001: Trait + Registry ─────────────────────────────────────────────────

mod fact_collector_trait {
    use super::*;

    /// A trivial collector for testing the trait contract.
    #[derive(Debug)]
    struct NoopCollector;

    impl FactCollector for NoopCollector {
        fn name(&self) -> &str {
            "Noop"
        }
        fn languages(&self) -> &[filescope_core::category::Language] {
            &[filescope_core::category::Language::TypeScript]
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

    #[test]
    fn noop_collector_returns_empty_output() {
        let alloc = Allocator::default();
        let source = "const x = 1;";
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();

        let output = NoopCollector.collect(&ctx, &mut interner, &mut diagnostics);
        assert!(output.dynamic_imports.is_empty());
        assert!(output.test_cases.is_empty());
    }

    #[test]
    fn collector_output_default_is_empty() {
        let output = CollectorOutput::default();
        assert!(output.dynamic_imports.is_empty());
        assert!(output.test_cases.is_empty());
    }

    #[test]
    fn trait_object_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Box<dyn FactCollector>>();
    }
}

mod collector_registry {
    use super::*;
    use filescope_facts::custom::registry::FactCollectorRegistry;

    #[test]
    fn new_registry_is_empty() {
        let registry = FactCollectorRegistry::new();
        assert!(registry.is_empty());
        assert_eq!(registry.collectors().len(), 0);
    }

    #[test]
    fn add_collector_increases_count() {
        /// Minimal collector for registry testing.
        #[derive(Debug)]
        struct StubCollector(&'static str);
        impl FactCollector for StubCollector {
            fn name(&self) -> &str {
                self.0
            }
            fn languages(&self) -> &[filescope_core::category::Language] {
                &[]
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

        let registry = FactCollectorRegistry::new()
            .add(StubCollector("A"))
            .add(StubCollector("B"));
        assert_eq!(registry.collectors().len(), 2);
        assert!(!registry.is_empty());
    }

    #[test]
    fn with_defaults_registers_four_collectors() {
        let registry = FactCollectorRegistry::new().with_defaults();
        assert_eq!(registry.collectors().len(), 4);

        let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
        assert!(names.contains(&"TestCase"));
        assert!(names.contains(&"JestMock"));
        assert!(names.contains(&"DynamicRequire"));
        assert!(names.contains(&"ReactLazy"));
    }
}

// ── FC-002: TestCaseCollector ────────────────────────────────────────────────

mod test_case_collector {
    use super::*;
    use filescope_facts::custom::test_case::TestCaseCollector;

    #[test]
    fn detects_describe_block() {
        let source = r#"
import { PLogger } from '@scope/logger';
describe('Logger tests', () => {
    const logger = new PLogger();
});
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = TestCaseCollector::new().collect(&ctx, &mut interner, &mut diag);
        let describes: Vec<_> = output
            .test_cases
            .iter()
            .filter(|t| t.kind == TestCaseKind::Describe)
            .collect();
        assert_eq!(describes.len(), 1);
        assert_eq!(describes[0].name, "Logger tests");
    }

    #[test]
    fn detects_it_block() {
        let source = r#"
import { PLogger } from '@scope/logger';
it('logs messages', () => {
    const logger = new PLogger();
});
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = TestCaseCollector::new().collect(&ctx, &mut interner, &mut diag);
        let its: Vec<_> = output
            .test_cases
            .iter()
            .filter(|t| t.kind == TestCaseKind::It)
            .collect();
        assert_eq!(its.len(), 1);
        assert_eq!(its[0].name, "logs messages");
    }

    #[test]
    fn detects_test_block() {
        let source = r#"
test('creates logger', () => {
    console.log('hello');
});
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = TestCaseCollector::new().collect(&ctx, &mut interner, &mut diag);
        let tests: Vec<_> = output
            .test_cases
            .iter()
            .filter(|t| t.kind == TestCaseKind::Test)
            .collect();
        assert_eq!(tests.len(), 1);
        assert_eq!(tests[0].name, "creates logger");
    }

    #[test]
    fn tracks_symbol_usage() {
        let source = r#"
import { PLogger } from '@scope/logger';
import { createEnvConfig } from '@scope/env-config';
it('logs messages', () => {
    const logger = new PLogger();
});
it('creates config', () => {
    const config = createEnvConfig();
});
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        // Build import records so the collector knows about imported symbols.
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        // Parse with the real parser to get imports
        let parsed = filescope_parser::parse_typescript(
            source,
            file_id(),
            false,
            false,
            &mut interner,
            &mut diag,
        );
        let ctx = make_context(&program, source, &path, file_id(), false, &parsed.imports);

        let output = TestCaseCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert_eq!(output.test_cases.len(), 2);

        let log_test = &output.test_cases[0];
        assert_eq!(log_test.name, "logs messages");
        let symbols: Vec<_> = log_test
            .symbols_used
            .iter()
            .map(|s| s.resolve(&interner))
            .collect();
        assert!(symbols.contains(&"PLogger"));
        assert!(!symbols.contains(&"createEnvConfig"));

        let config_test = &output.test_cases[1];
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
    fn no_test_blocks_returns_empty() {
        let source = r#"
import { foo } from './module';
export const bar = foo();
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = TestCaseCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert!(output.test_cases.is_empty());
    }

    #[test]
    fn nested_describe_and_it() {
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
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let parsed = filescope_parser::parse_typescript(
            source,
            file_id(),
            false,
            false,
            &mut interner,
            &mut diag,
        );
        let ctx = make_context(&program, source, &path, file_id(), false, &parsed.imports);

        let output = TestCaseCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert!(output.test_cases.len() >= 3); // 1 describe + 2 its

        let its: Vec<_> = output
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

    #[test]
    fn collector_name_is_test_case() {
        assert_eq!(TestCaseCollector::new().name(), "TestCase");
    }

    #[test]
    fn applies_to_all_ts_family_languages() {
        let collector = TestCaseCollector::new();
        let languages = collector.languages();
        assert!(languages.contains(&filescope_core::category::Language::TypeScript));
        assert!(languages.contains(&filescope_core::category::Language::TypeScriptReact));
        assert!(languages.contains(&filescope_core::category::Language::JavaScript));
        assert!(languages.contains(&filescope_core::category::Language::JavaScriptReact));
    }
}

// ── FC-003: JestMockCollector ────────────────────────────────────────────────

mod jest_mock_collector {
    use super::*;
    use filescope_facts::custom::jest_mock::JestMockCollector;

    #[test]
    fn detects_jest_mock_call() {
        let source = r#"jest.mock('./utils');"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = JestMockCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert_eq!(output.dynamic_imports.len(), 1);

        let specifier = output.dynamic_imports[0].specifier.resolve(&interner);
        assert_eq!(specifier, "./utils");
    }

    #[test]
    fn detects_multiple_jest_mock_calls() {
        let source = r#"
jest.mock('./utils');
jest.mock('../helpers');
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = JestMockCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert_eq!(output.dynamic_imports.len(), 2);
    }

    #[test]
    fn ignores_non_jest_mock_member_calls() {
        let source = r#"
foo.mock('./utils');
jest.fn();
jest.spyOn(obj, 'method');
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = JestMockCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert!(output.dynamic_imports.is_empty());
    }

    #[test]
    fn ignores_jest_mock_without_string_arg() {
        let source = r#"jest.mock(dynamicVar);"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = JestMockCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert!(output.dynamic_imports.is_empty());
    }

    #[test]
    fn produces_no_test_cases() {
        let source = r#"jest.mock('./utils');"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = JestMockCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert!(output.test_cases.is_empty());
    }

    #[test]
    fn collector_name_is_jest_mock() {
        assert_eq!(JestMockCollector::new().name(), "JestMock");
    }
}

// ── FC-004: DynamicRequireCollector ──────────────────────────────────────────

mod dynamic_require_collector {
    use super::*;
    use filescope_facts::custom::dynamic_require::DynamicRequireCollector;

    #[test]
    fn detects_require_call() {
        let source = r#"const m = require('./module');"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = DynamicRequireCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert_eq!(output.dynamic_imports.len(), 1);

        let specifier = output.dynamic_imports[0].specifier.resolve(&interner);
        assert_eq!(specifier, "./module");
    }

    #[test]
    fn detects_multiple_require_calls() {
        let source = r#"
const a = require('./a');
const b = require('./b');
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = DynamicRequireCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert_eq!(output.dynamic_imports.len(), 2);
    }

    #[test]
    fn ignores_require_without_string_arg() {
        let source = r#"const m = require(dynamicVar);"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = DynamicRequireCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert!(output.dynamic_imports.is_empty());
    }

    #[test]
    fn ignores_non_require_function_calls() {
        let source = r#"const m = notRequire('./module');"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = DynamicRequireCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert!(output.dynamic_imports.is_empty());
    }

    #[test]
    fn collector_name_is_dynamic_require() {
        assert_eq!(DynamicRequireCollector::new().name(), "DynamicRequire");
    }
}

// ── FC-004: ReactLazyCollector ───────────────────────────────────────────────

mod react_lazy_collector {
    use super::*;
    use filescope_facts::custom::react_lazy::ReactLazyCollector;

    #[test]
    fn detects_dynamic_import_expression() {
        let source = r#"const Comp = React.lazy(() => import('./Component'));"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = ReactLazyCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert_eq!(output.dynamic_imports.len(), 1);

        let specifier = output.dynamic_imports[0].specifier.resolve(&interner);
        assert_eq!(specifier, "./Component");
    }

    #[test]
    fn detects_bare_dynamic_import() {
        let source = r#"import('./lazy-module');"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = ReactLazyCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert_eq!(output.dynamic_imports.len(), 1);

        let specifier = output.dynamic_imports[0].specifier.resolve(&interner);
        assert_eq!(specifier, "./lazy-module");
    }

    #[test]
    fn ignores_import_without_string_arg() {
        let source = r#"import(dynamicVar);"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = ReactLazyCollector::new().collect(&ctx, &mut interner, &mut diag);
        assert!(output.dynamic_imports.is_empty());
    }

    #[test]
    fn collector_name_is_react_lazy() {
        assert_eq!(ReactLazyCollector::new().name(), "ReactLazy");
    }
}

// ── FC-005: Pipeline integration ─────────────────────────────────────────────

mod pipeline_integration {
    use super::*;
    use filescope_facts::custom::registry::FactCollectorRegistry;

    #[test]
    fn extract_file_fact_runs_collectors() {
        // Verify that extract_file_fact with a registry runs collectors and
        // merges their output into the ParsedFile.
        use filescope_core::vfs::MemoryFs;
        use std::path::Path;

        let root = Path::new("/project");
        let file_path = root.join("src/test.test.ts");
        let source = r#"
import { foo } from './foo';
jest.mock('./bar');
describe('suite', () => {
    it('works', () => { foo(); });
});
"#;
        let mut vfs = MemoryFs::new();
        vfs.add(&file_path, source);

        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let file_id = FileId::new(interner.intern(file_path.to_str().unwrap()));

        let registry = FactCollectorRegistry::new().with_defaults();
        let fact = filescope_facts::extract::extract_file_fact(
            &file_path,
            root,
            file_id,
            &mut interner,
            &vfs,
            &mut diagnostics,
            &registry,
        );

        let fact = fact.expect("should extract fact");

        // TestCaseCollector should have found describe + it
        assert!(
            fact.parsed.test_cases.len() >= 2,
            "expected at least 2 test cases, got {}",
            fact.parsed.test_cases.len()
        );

        // JestMockCollector should have found jest.mock('./bar')
        let jest_mock_specifiers: Vec<_> = fact
            .parsed
            .dynamic_imports
            .iter()
            .map(|d| d.specifier.resolve(&interner))
            .collect();
        assert!(
            jest_mock_specifiers.contains(&"./bar"),
            "expected jest.mock('./bar') in dynamic_imports, got: {:?}",
            jest_mock_specifiers
        );
    }

    #[test]
    fn empty_registry_produces_no_test_cases() {
        use filescope_core::vfs::MemoryFs;
        use std::path::Path;

        let root = Path::new("/project");
        let file_path = root.join("src/test.test.ts");
        let source = r#"
describe('suite', () => {
    it('works', () => {});
});
"#;
        let mut vfs = MemoryFs::new();
        vfs.add(&file_path, source);

        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let file_id = FileId::new(interner.intern(file_path.to_str().unwrap()));

        let registry = FactCollectorRegistry::new(); // no collectors
        let fact = filescope_facts::extract::extract_file_fact(
            &file_path,
            root,
            file_id,
            &mut interner,
            &vfs,
            &mut diagnostics,
            &registry,
        );

        let fact = fact.expect("should extract fact");
        // With no TestCaseCollector registered, test_cases should be empty.
        assert!(
            fact.parsed.test_cases.is_empty(),
            "expected no test cases with empty registry"
        );
    }

    #[test]
    fn collect_facts_threads_registry() {
        use filescope_core::vfs::MemoryFs;
        use std::path::{Path, PathBuf};

        let root = Path::new("/project");
        let file_path = root.join("src/app.test.ts");
        let source = r#"
test('hello', () => {});
"#;
        let mut vfs = MemoryFs::new();
        vfs.add(&file_path, source);

        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let registry = FactCollectorRegistry::new().with_defaults();

        let (facts, _profile, _sub_timing) = filescope_facts::collection::collect_facts(
            &[file_path.clone()],
            root,
            &mut interner,
            &vfs,
            &mut diagnostics,
            &registry,
            None,
            None,
        );

        // Should have one fact with one test case.
        assert_eq!(facts.len(), 1);
        let fact = facts.iter().next().unwrap().1;
        assert!(!fact.parsed.test_cases.is_empty());
    }
}
