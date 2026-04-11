//! Integration tests for PHP support against real OSS repositories.
//!
//! All tests are `#[ignore]` because they require a network clone.  Run with:
//!
//! ```bash
//! cargo nextest run -p integration-tests --run-ignored=all -E 'test(php_oss::)'
//! ```
//!
//! These are smoke tests: they verify the full PHP pipeline (discovery,
//! parsing, namespace index, resolution, graph construction) runs without
//! panicking on real-world codebases and produces sensible output.

use std::time::Instant;

use filescope_core::vfs::OsFs;
use filescope_core::workspace::WorkspaceDiscovery;
use filescope_core::ErrorCode;
use filescope_discovery::ComposerWorkspaceDiscovery;
use filescope_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use filescope_graph::reducer::cache::ReducerCache;
use integration_tests::harness::RepoFixture;
use integration_tests::repos;
use integration_tests::suite::collect_php_files;

mod php_oss {
    use super::*;

    // ── Laravel Framework ────────────────────────────────────────────────────

    fn setup_laravel() -> (RepoFixture, Vec<std::path::PathBuf>) {
        let (name, url, commit) = repos::LARAVEL_FRAMEWORK;
        let fixture = RepoFixture::ensure(name, url, commit);
        // Exclude tests directory to keep the file count manageable and avoid
        // any PHP syntax that exercises edge cases in test stubs.
        let files = collect_php_files(&fixture.root, &["tests/"]);
        assert!(
            !files.is_empty(),
            "expected .php files in laravel/framework, found none"
        );
        (fixture, files)
    }

    fn build_laravel_graph(
        fixture: &RepoFixture,
        files: &[std::path::PathBuf],
    ) -> (
        GraphBuildResult,
        filescope_core::workspace::WorkspaceTopology,
    ) {
        let vfs = OsFs;
        let topology = ComposerWorkspaceDiscovery
            .discover(&fixture.root, &vfs)
            .unwrap_or_else(|_| filescope_core::workspace::WorkspaceTopology::empty());

        let input = PipelineInput {
            files,
            root: &fixture.root,
            topology: &topology,
            vfs: &vfs,
            file_set: None,
            extension_index: None,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
        };
        let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
        (result, topology)
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn laravel_discovers_php_files() {
        let (_fixture, files) = setup_laravel();
        assert!(
            files.len() >= 100,
            "expected ≥100 .php files in laravel/framework, found {}",
            files.len()
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn laravel_composer_discovery_finds_package() {
        let (fixture, files) = setup_laravel();
        let (_, topology) = build_laravel_graph(&fixture, &files);
        assert!(
            !topology.packages().is_empty(),
            "expected Composer to discover ≥1 package from composer.json"
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn laravel_graph_has_nodes_for_php_files() {
        let (fixture, files) = setup_laravel();
        let (result, _) = build_laravel_graph(&fixture, &files);
        assert_eq!(
            result.graph.node_count(),
            files.len(),
            "graph should contain one node per PHP file"
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn laravel_parser_extracts_imports() {
        let (fixture, files) = setup_laravel();
        let (result, _) = build_laravel_graph(&fixture, &files);
        let files_with_imports = result
            .graph
            .nodes()
            .filter(|n| !result.graph.has_no_imports(n.file_id))
            .count();
        assert!(
            files_with_imports >= 10,
            "expected ≥10 files with resolved PHP imports, found {}",
            files_with_imports
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn laravel_parse_errors_within_threshold() {
        let (fixture, files) = setup_laravel();
        let (result, _) = build_laravel_graph(&fixture, &files);
        let parse_errors = result
            .diagnostics
            .diagnostics()
            .iter()
            .filter(|d| d.code == ErrorCode::ParseError)
            .count();
        // Allow a small threshold — PHP has valid syntax variations the lexer
        // may not cover perfectly on edge cases.
        assert!(
            parse_errors <= 5,
            "expected ≤5 parse errors for laravel/framework, got {}",
            parse_errors
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn laravel_builds_within_time_budget() {
        let (fixture, files) = setup_laravel();
        let start = Instant::now();
        let _ = build_laravel_graph(&fixture, &files);
        assert!(
            start.elapsed().as_secs() < 60,
            "laravel graph build exceeded 60s time budget"
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn laravel_files_have_php_namespace_annotations() {
        let (fixture, files) = setup_laravel();
        let (result, _) = build_laravel_graph(&fixture, &files);
        let files_with_namespace: usize = result
            .parsed_files
            .values()
            .filter(|pf| pf.annotations.get::<String>("php.namespace").is_some())
            .count();
        assert!(
            files_with_namespace >= 50,
            "expected ≥50 files with php.namespace annotation, found {}",
            files_with_namespace
        );
    }

    // ── Matomo ───────────────────────────────────────────────────────────────

    fn setup_matomo() -> (RepoFixture, Vec<std::path::PathBuf>) {
        let (name, url, commit) = repos::MATOMO;
        let fixture = RepoFixture::ensure(name, url, commit);
        // Exclude tests and vendor from the file collection.
        let files = collect_php_files(&fixture.root, &["tests/", "vendor/"]);
        assert!(
            !files.is_empty(),
            "expected .php files in matomo-org/matomo, found none"
        );
        (fixture, files)
    }

    fn build_matomo_graph(
        fixture: &RepoFixture,
        files: &[std::path::PathBuf],
    ) -> (
        GraphBuildResult,
        filescope_core::workspace::WorkspaceTopology,
    ) {
        let vfs = OsFs;
        let topology = ComposerWorkspaceDiscovery
            .discover(&fixture.root, &vfs)
            .unwrap_or_else(|_| filescope_core::workspace::WorkspaceTopology::empty());

        let input = PipelineInput {
            files,
            root: &fixture.root,
            topology: &topology,
            vfs: &vfs,
            file_set: None,
            extension_index: None,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
        };
        let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
        (result, topology)
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn matomo_discovers_php_files() {
        let (_fixture, files) = setup_matomo();
        assert!(
            files.len() >= 100,
            "expected ≥100 .php files in matomo-org/matomo (excluding tests/vendor), found {}",
            files.len()
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn matomo_graph_has_nodes_for_php_files() {
        let (fixture, files) = setup_matomo();
        let (result, _) = build_matomo_graph(&fixture, &files);
        assert_eq!(
            result.graph.node_count(),
            files.len(),
            "graph should contain one node per PHP file"
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn matomo_parser_extracts_imports() {
        let (fixture, files) = setup_matomo();
        let (result, _) = build_matomo_graph(&fixture, &files);
        let files_with_imports = result
            .graph
            .nodes()
            .filter(|n| !result.graph.has_no_imports(n.file_id))
            .count();
        assert!(
            files_with_imports >= 10,
            "expected ≥10 files with resolved PHP imports, found {}",
            files_with_imports
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn matomo_builds_without_panic() {
        // A pure smoke test — if this completes without panic, the pipeline
        // handled the mixed PSR-4 + classmap codebase without crashing.
        let (fixture, files) = setup_matomo();
        let _ = build_matomo_graph(&fixture, &files);
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn matomo_builds_within_time_budget() {
        let (fixture, files) = setup_matomo();
        let start = Instant::now();
        let _ = build_matomo_graph(&fixture, &files);
        assert!(
            start.elapsed().as_secs() < 120,
            "matomo graph build exceeded 120s time budget"
        );
    }
}
