//! Tests for the FactCollector trait, registry, and all built-in collector implementations.
//!
//! These tests serve as the spec for brief 19 (fact-collector-plugins).
//! Each module maps to a task in the `fact-collectors` plan.
mod common;

use common::collect_for_test;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, ModuleSpecifier, RootRelativePath};
use soll_facts::custom::traits::{
    AstContext, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};
use soll_parser::types::ImportRecord;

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
        fn languages(&self) -> &[soll_core::category::Language] {
            &[soll_core::category::Language::TypeScript]
        }
        fn ast_requirement(&self) -> soll_facts::custom::traits::AstRequirement {
            soll_facts::custom::traits::AstRequirement::None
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

        let output = collect_for_test(&NoopCollector, &ctx, &mut interner, &mut diagnostics);
        assert!(output.import_actions.is_empty());
    }

    #[test]
    fn collector_output_default_is_empty() {
        let output = CollectorOutput::default();
        assert!(output.import_actions.is_empty());
    }

    #[test]
    fn trait_object_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Box<dyn FactCollector>>();
    }
}

mod collector_registry {
    use super::*;
    use soll_facts::custom::registry::FactCollectorRegistry;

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
            fn languages(&self) -> &[soll_core::category::Language] {
                &[]
            }
            fn ast_requirement(&self) -> soll_facts::custom::traits::AstRequirement {
                soll_facts::custom::traits::AstRequirement::None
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
    fn with_defaults_registers_twenty_collectors() {
        let registry = FactCollectorRegistry::new().with_defaults();
        assert_eq!(registry.collectors().len(), 20);

        let names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
        assert!(names.contains(&"JestMock"));
        assert!(names.contains(&"JestConfig"));
        assert!(names.contains(&"VitestConfig"));
        assert!(names.contains(&"VitestMock"));
        assert!(names.contains(&"VitestInSource"));
        assert!(names.contains(&"BunConfig"));
        assert!(!names.contains(&"BunMock"));
        assert!(names.contains(&"ViteConfig"));
        assert!(names.contains(&"DynamicRequire"));
        assert!(names.contains(&"ReactLazy"));
        assert!(names.contains(&"PhpExport"));
        assert!(names.contains(&"RustCfg"));
        assert!(names.contains(&"RustTest"));
        assert!(names.contains(&"RustMacroUse"));
        assert!(names.contains(&"RustVisibility"));
        assert!(names.contains(&"RustPathRef"));
    }
}

// ── FC-003: JestMockCollector ────────────────────────────────────────────────

mod jest_mock_collector {
    use super::*;
    use soll_facts::custom::jest_mock::JestMockCollector;

    #[test]
    fn jest_mock_call_gives_no_action() {
        let source = r#"jest.mock('./utils');"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = collect_for_test(&JestMockCollector::new(), &ctx, &mut interner, &mut diag);
        assert!(output.import_actions.is_empty());
    }

    #[test]
    fn mock_family_calls_never_remove_an_edge() {
        let source = r#"
jest.mock('./a');
jest.doMock('./b', () => ({}));
jest.unmock('./c');
jest.dontMock('./d');
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = collect_for_test(&JestMockCollector::new(), &ctx, &mut interner, &mut diag);
        assert!(output.import_actions.is_empty());
    }

    #[test]
    fn require_actual_adds_an_edge_and_mock_of_the_same_path_does_not_remove_it() {
        let source = r#"
jest.mock('./utils');
const actual = jest.requireActual('./utils');
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = collect_for_test(&JestMockCollector::new(), &ctx, &mut interner, &mut diag);
        assert_eq!(output.import_actions.len(), 1);
        let spec = ModuleSpecifier::new(interner.intern("./utils"));
        assert!(matches!(
            output.import_actions.get(&spec),
            Some(ImportAction::Add { .. })
        ));
    }

    #[test]
    fn require_actual_inside_a_mock_factory_adds_an_edge() {
        let source = r#"
jest.mock('./utils', () => {
  const actual = jest.requireActual('./utils');
  return actual;
});
"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = collect_for_test(&JestMockCollector::new(), &ctx, &mut interner, &mut diag);
        let spec = ModuleSpecifier::new(interner.intern("./utils"));
        assert!(matches!(
            output.import_actions.get(&spec),
            Some(ImportAction::Add { .. })
        ));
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

        let output = collect_for_test(&JestMockCollector::new(), &ctx, &mut interner, &mut diag);
        assert!(output.import_actions.is_empty());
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

        let output = collect_for_test(&JestMockCollector::new(), &ctx, &mut interner, &mut diag);
        assert!(output.import_actions.is_empty());
    }

    #[test]
    fn collector_name_is_jest_mock() {
        assert_eq!(JestMockCollector::new().name(), "JestMock");
    }
}

// ── FC-004: DynamicRequireCollector ──────────────────────────────────────────

mod dynamic_require_collector {
    use super::*;
    use soll_facts::custom::dynamic_require::DynamicRequireCollector;

    #[test]
    fn detects_require_call() {
        let source = r#"const m = require('./module');"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = collect_for_test(
            &DynamicRequireCollector::new(),
            &ctx,
            &mut interner,
            &mut diag,
        );
        assert_eq!(output.import_actions.len(), 1);

        let spec = ModuleSpecifier::new(interner.intern("./module"));
        assert!(matches!(
            output.import_actions.get(&spec),
            Some(ImportAction::Add { .. })
        ));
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

        let output = collect_for_test(
            &DynamicRequireCollector::new(),
            &ctx,
            &mut interner,
            &mut diag,
        );
        assert_eq!(output.import_actions.len(), 2);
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

        let output = collect_for_test(
            &DynamicRequireCollector::new(),
            &ctx,
            &mut interner,
            &mut diag,
        );
        assert!(output.import_actions.is_empty());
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

        let output = collect_for_test(
            &DynamicRequireCollector::new(),
            &ctx,
            &mut interner,
            &mut diag,
        );
        assert!(output.import_actions.is_empty());
    }

    fn import_actions_of(source: &str) -> Vec<String> {
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = collect_for_test(
            &DynamicRequireCollector::new(),
            &ctx,
            &mut interner,
            &mut diag,
        );
        let mut specifiers: Vec<String> = output
            .import_actions
            .iter()
            .filter(|(_, action)| matches!(action, ImportAction::Add { .. }))
            .map(|(spec, _)| spec.resolve(&interner).to_string())
            .collect();
        specifiers.sort();
        specifiers
    }

    #[test]
    fn detects_import_equals_require() {
        assert_eq!(
            import_actions_of("import m = require('./module');"),
            vec!["./module".to_string()]
        );
    }

    #[test]
    fn detects_export_import_equals_require() {
        assert_eq!(
            import_actions_of("export import m = require('./module');"),
            vec!["./module".to_string()]
        );
    }

    #[test]
    fn ignores_import_equals_entity_name() {
        assert!(import_actions_of("import m = Foo.Bar;\nimport n = Baz;").is_empty());
    }

    #[test]
    fn collector_name_is_dynamic_require() {
        assert_eq!(DynamicRequireCollector::new().name(), "DynamicRequire");
    }
}

// ── FC-004: ReactLazyCollector ───────────────────────────────────────────────

mod react_lazy_collector {
    use super::*;
    use soll_facts::custom::react_lazy::ReactLazyCollector;

    #[test]
    fn detects_dynamic_import_expression() {
        let source = r#"const Comp = React.lazy(() => import('./Component'));"#;
        let alloc = Allocator::default();
        let program = parse_source(&alloc, source, false);
        let path = rel_path();
        let ctx = make_context(&program, source, &path, file_id(), false, &[]);
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();

        let output = collect_for_test(&ReactLazyCollector::new(), &ctx, &mut interner, &mut diag);
        assert_eq!(output.import_actions.len(), 1);

        let spec = ModuleSpecifier::new(interner.intern("./Component"));
        assert!(matches!(
            output.import_actions.get(&spec),
            Some(ImportAction::Add { .. })
        ));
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

        let output = collect_for_test(&ReactLazyCollector::new(), &ctx, &mut interner, &mut diag);
        assert_eq!(output.import_actions.len(), 1);

        let spec = ModuleSpecifier::new(interner.intern("./lazy-module"));
        assert!(matches!(
            output.import_actions.get(&spec),
            Some(ImportAction::Add { .. })
        ));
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

        let output = collect_for_test(&ReactLazyCollector::new(), &ctx, &mut interner, &mut diag);
        assert!(output.import_actions.is_empty());
    }

    #[test]
    fn collector_name_is_react_lazy() {
        assert_eq!(ReactLazyCollector::new().name(), "ReactLazy");
    }
}

// ── FC-005: Pipeline integration ─────────────────────────────────────────────

mod pipeline_integration {
    use super::*;
    use soll_facts::custom::registry::FactCollectorRegistry;

    #[test]
    fn extract_file_fact_runs_collectors() {
        // Verify that extract_file_fact with a registry runs collectors and
        // merges their output into the ParsedFile.
        use soll_core::vfs::MemoryFs;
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
        let fact = soll_facts::extract::extract_file_fact(
            &file_path,
            root,
            file_id,
            &mut interner,
            &vfs,
            &mut diagnostics,
            &registry,
        );

        let fact = fact.expect("should extract fact");

        // JestMockCollector gives no action for jest.mock('./bar').
        let dynamic_specifiers: Vec<_> = fact
            .parsed
            .imports
            .iter()
            .filter(|i| i.is_dynamic)
            .map(|d| d.specifier.resolve(&interner))
            .collect();
        assert!(
            !dynamic_specifiers.contains(&"./bar"),
            "jest.mock('./bar') should NOT appear in dynamic imports (it gives no action), got: {:?}",
            dynamic_specifiers
        );

        // The static import for './foo' should still be present.
        let static_specifiers: Vec<_> = fact
            .parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(
            static_specifiers.contains(&"./foo"),
            "expected static import './foo' to remain, got: {:?}",
            static_specifiers
        );
    }

    #[test]
    fn collect_facts_threads_registry() {
        use soll_core::vfs::MemoryFs;
        use std::path::Path;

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

        let ctx = soll_facts::collection::CollectFactsContext {
            root,
            vfs: &vfs,
            registry: &registry,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (facts, _profile, _sub_timing) = soll_facts::collection::collect_facts(
            std::slice::from_ref(&file_path),
            &mut interner,
            &mut diagnostics,
            &ctx,
            None,
        );

        // Should have one fact.
        assert_eq!(facts.len(), 1);
    }
}
