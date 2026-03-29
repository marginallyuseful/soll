//! Integration tests validating parser patterns against real OSS repository files.
//!
//! Each test parses a single file from a pinned OSS repo and asserts that
//! the expected import/export/test-case pattern is present. Assertions are
//! structural (e.g. "at least one import with `names.len() == 1`") rather
//! than exact-value, making them resilient to upstream refactors.
//!
//! All tests are `#[ignore]` because they require git-cloned fixtures.
//! Run with:
//!
//! ```bash
//! cargo nextest run -p integration-tests --run-ignored=all -E 'test(pattern_)'
//! ```

use filescope_parser::types::{ExportKind, TestCaseKind};
use integration_tests::harness::RepoFixture;
use integration_tests::parse_helper::parse_fixture_file;
use integration_tests::repos::{TRPC, TURBOREPO};

/// Ensures the trpc fixture is cloned and returns a [`RepoFixture`].
fn trpc_fixture() -> RepoFixture {
    RepoFixture::ensure(TRPC.0, TRPC.1, TRPC.2)
}

/// Ensures the turborepo fixture is cloned and returns a [`RepoFixture`].
fn turborepo_fixture() -> RepoFixture {
    RepoFixture::ensure(TURBOREPO.0, TURBOREPO.1, TURBOREPO.2)
}

mod imports {
    use super::*;

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_named_import_single() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "www/og-image/utils/zodParams.ts");
        // At least one import with exactly 1 named binding, no default, no namespace, not type-only.
        let found = result.parsed.imports.iter().any(|imp| {
            imp.names.len() == 1
                && imp.default.is_none()
                && imp.namespace.is_none()
                && !imp.is_type_only
        });
        assert!(
            found,
            "expected at least one single-named import (no default, no namespace, not type-only)"
        );
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_named_import_multiple() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "www/scripts/check-twoslash.ts");
        // At least one import with 2+ named bindings.
        let found = result.parsed.imports.iter().any(|imp| imp.names.len() >= 2);
        assert!(found, "expected at least one import with 2+ named bindings");
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_named_import_with_alias() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "packages/tests/server/validators.test.ts");
        // At least one import with a named binding where local != imported.
        let found = result
            .parsed
            .imports
            .iter()
            .any(|imp| imp.names.iter().any(|n| n.local != n.imported));
        assert!(
            found,
            "expected at least one import with an aliased named binding (local != imported)"
        );
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_default_import() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "www/docusaurus.config.ts");
        // At least one import with a default binding.
        let found = result
            .parsed
            .imports
            .iter()
            .any(|imp| imp.default.is_some() && !imp.is_type_only);
        assert!(found, "expected at least one default import");
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_namespace_import() {
        let fixture = trpc_fixture();
        let result =
            parse_fixture_file(&fixture, "examples/openapi-codegen/src/scripts/codegen.ts");
        // At least one import with a namespace binding.
        let found = result
            .parsed
            .imports
            .iter()
            .any(|imp| imp.namespace.is_some());
        assert!(found, "expected at least one namespace import");
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_combined_default_and_named() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(
            &fixture,
            "examples/next-sse-chat/src/server/routers/channel.ts",
        );
        // At least one import with both a default and at least one named binding.
        let found = result
            .parsed
            .imports
            .iter()
            .any(|imp| imp.default.is_some() && !imp.names.is_empty());
        assert!(
            found,
            "expected at least one import with both default and named bindings"
        );
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_side_effect_import() {
        let fixture = turborepo_fixture();
        let result = parse_fixture_file(
            &fixture,
            "examples/with-typeorm/packages/typeorm-service/src/orm-config.ts",
        );
        // At least one side-effect import (no bindings at all).
        let found = result.parsed.imports.iter().any(|imp| imp.is_side_effect);
        assert!(found, "expected at least one side-effect import");
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_dynamic_import_literal() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "packages/next/src/ssrPrepass.ts");
        // At least one dynamic import with a string-literal specifier.
        assert!(
            !result.parsed.dynamic_imports.is_empty(),
            "expected at least one dynamic import"
        );
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_type_only_named_import() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "www/docusaurus.config.ts");
        // At least one type-only import with named bindings.
        let found = result
            .parsed
            .imports
            .iter()
            .any(|imp| imp.is_type_only && !imp.names.is_empty());
        assert!(
            found,
            "expected at least one type-only import with named bindings"
        );
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_type_only_default_import() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "packages/server/src/adapters/ws.ts");
        // At least one type-only import with a default binding.
        let found = result
            .parsed
            .imports
            .iter()
            .any(|imp| imp.is_type_only && imp.default.is_some());
        assert!(
            found,
            "expected at least one type-only import with a default binding"
        );
    }
}

mod exports {
    use super::*;

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_named_export_list() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "www/src/utils/handleSmoothScrollToSection.ts");
        // At least one Named export with 1+ names and no re-export source.
        let found = result
            .parsed
            .exports
            .iter()
            .any(|exp| matches!(exp.kind, ExportKind::Named) && !exp.names.is_empty());
        assert!(
            found,
            "expected at least one named export list (ExportKind::Named with names)"
        );
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_named_export_with_alias() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(
            &fixture,
            "examples/.experimental/next-app-dir/src/app/api/trpc/[trpc]/route.ts",
        );
        // At least one named or re-export-named export where local != exported.
        let found = result
            .parsed
            .exports
            .iter()
            .any(|exp| exp.names.iter().any(|n| n.local != n.exported));
        assert!(
            found,
            "expected at least one export with an aliased name (local != exported)"
        );
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_inline_export() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "www/og-image/utils/zodParams.ts");
        // At least one Named export (inline export const/function/class).
        let found = result
            .parsed
            .exports
            .iter()
            .any(|exp| matches!(exp.kind, ExportKind::Named));
        assert!(
            found,
            "expected at least one inline export (ExportKind::Named)"
        );
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_default_export() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "www/docusaurus.config.ts");
        // At least one Default export.
        let found = result
            .parsed
            .exports
            .iter()
            .any(|exp| matches!(exp.kind, ExportKind::Default));
        assert!(found, "expected at least one default export");
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_wildcard_reexport() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "packages/next/src/index.ts");
        // At least one ReExportWildcard.
        let found = result
            .parsed
            .exports
            .iter()
            .any(|exp| matches!(exp.kind, ExportKind::ReExportWildcard { .. }));
        assert!(found, "expected at least one wildcard re-export");
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_barrel_file() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(
            &fixture,
            "packages/react-query/src/shared/polymorphism/index.ts",
        );
        // At least 3 ReExportWildcard exports (barrel file pattern).
        let wildcard_count = result
            .parsed
            .exports
            .iter()
            .filter(|exp| matches!(exp.kind, ExportKind::ReExportWildcard { .. }))
            .count();
        assert!(
            wildcard_count >= 3,
            "expected at least 3 wildcard re-exports (barrel file), found {wildcard_count}"
        );
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_named_reexport() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "packages/react-query/src/server/index.ts");
        // At least one ReExportNamed.
        let found = result
            .parsed
            .exports
            .iter()
            .any(|exp| matches!(exp.kind, ExportKind::ReExportNamed { .. }));
        assert!(found, "expected at least one named re-export");
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_named_reexport_with_alias() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, "packages/server/src/adapters/next-app-dir.ts");
        // At least one ReExportNamed with an alias (local != exported).
        let found = result.parsed.exports.iter().any(|exp| {
            matches!(exp.kind, ExportKind::ReExportNamed { .. })
                && exp.names.iter().any(|n| n.local != n.exported)
        });
        assert!(
            found,
            "expected at least one named re-export with alias (local != exported)"
        );
    }
}

mod test_cases {
    use super::*;

    const TEST_FILE: &str = "packages/react-query/test/createQueryUtils.test.ts";

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_describe_block() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, TEST_FILE);
        // At least one Describe test case.
        let found = result
            .parsed
            .test_cases
            .iter()
            .any(|tc| tc.kind == TestCaseKind::Describe);
        assert!(found, "expected at least one describe block");
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_it_or_test_block() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, TEST_FILE);
        // At least one It or Test test case.
        let found = result
            .parsed
            .test_cases
            .iter()
            .any(|tc| tc.kind == TestCaseKind::It || tc.kind == TestCaseKind::Test);
        assert!(found, "expected at least one it/test block");
    }

    #[test]
    #[ignore = "requires OSS repo clone"]
    fn pattern_nested_describe_it_with_symbols() {
        let fixture = trpc_fixture();
        let result = parse_fixture_file(&fixture, TEST_FILE);
        // A describe exists, an it/test exists, and at least one it/test has symbols_used.len() >= 1.
        let has_describe = result
            .parsed
            .test_cases
            .iter()
            .any(|tc| tc.kind == TestCaseKind::Describe);
        let has_it_or_test = result
            .parsed
            .test_cases
            .iter()
            .any(|tc| tc.kind == TestCaseKind::It || tc.kind == TestCaseKind::Test);
        let has_symbols = result.parsed.test_cases.iter().any(|tc| {
            (tc.kind == TestCaseKind::It || tc.kind == TestCaseKind::Test)
                && !tc.symbols_used.is_empty()
        });
        assert!(has_describe, "expected at least one describe block");
        assert!(has_it_or_test, "expected at least one it/test block");
        assert!(
            has_symbols,
            "expected at least one it/test block with symbols_used.len() >= 1"
        );
    }
}
