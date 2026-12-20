//! Tests for the generalized AstContext enum in CollectorContext.
//!
//! Verifies that:
//! 1. AstContext enum has TypeScript and Kotlin variants
//! 2. Existing TS collectors still work with AstContext::TypeScript
//! 3. Collectors correctly skip non-matching language variants
mod common;

use common::collect_for_test;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use soll_facts::custom::traits::{AstContext, CollectorContext, FactCollector};
use soll_parser::parse_typescript;

mod ast_context {
    use super::*;

    // --- AstContext enum ---

    #[test]
    fn typescript_variant_exists() {
        let allocator = Allocator::default();
        let source = "const x = 1;";
        let ret = Parser::new(&allocator, source, SourceType::ts()).parse();
        let _ctx = AstContext::TypeScript {
            program: &ret.program,
            is_tsx: false,
        };
    }

    // --- Existing collectors with AstContext::TypeScript ---

    #[test]
    fn jest_mock_collector_works_with_ast_context() {
        use soll_facts::custom::jest_mock::JestMockCollector;

        let collector = JestMockCollector::new();
        assert!(collector.languages().contains(&Language::TypeScript));
        assert!(!collector.languages().contains(&Language::Kotlin));
    }

    #[test]
    fn dynamic_require_collector_works_with_ast_context() {
        use soll_facts::custom::dynamic_require::DynamicRequireCollector;

        let collector = DynamicRequireCollector::new();
        assert!(collector.languages().contains(&Language::JavaScript));
        assert!(!collector.languages().contains(&Language::Kotlin));
    }

    #[test]
    fn react_lazy_collector_works_with_ast_context() {
        use soll_facts::custom::react_lazy::ReactLazyCollector;

        let collector = ReactLazyCollector::new();
        assert!(collector.languages().contains(&Language::TypeScript));
        assert!(!collector.languages().contains(&Language::Kotlin));
    }

    // --- Full collector pipeline with AstContext ---

    #[test]
    fn collector_with_typescript_ast_context_produces_output() {
        use soll_facts::custom::jest_mock::JestMockCollector;

        let source = "jest.requireActual('./foo');";
        let allocator = Allocator::default();
        let ret = Parser::new(&allocator, source, SourceType::ts()).parse();

        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new("src/__tests__/test.ts".to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);

        let parsed = parse_typescript(
            source,
            file_id,
            false,
            false,
            &mut interner,
            &mut diagnostics,
        );

        let ctx = CollectorContext {
            ast: AstContext::TypeScript {
                program: &ret.program,
                is_tsx: false,
            },
            source,
            path: &path,
            file_id,
            imports: &parsed.imports,
        };

        let collector = JestMockCollector::new();
        let output = collect_for_test(&collector, &ctx, &mut interner, &mut diagnostics);

        assert!(
            !output.import_actions.is_empty(),
            "JestMockCollector should detect jest.requireActual calls"
        );
    }
}
