//! Integration tests for Kotlin support against spring-petclinic.
//!
//! All tests are `#[ignore]` because they require a network clone.  Run with:
//!
//! ```bash
//! cargo nextest run -p integration-tests --run-ignored=all -E 'test(kotlin_oss::)'
//! ```

use std::time::Instant;

use integration_tests::harness::RepoFixture;
use integration_tests::repos;
use integration_tests::suite::{collect_kt_files, plugin_pipeline_builder};
use soll_core::vfs::OsFs;
use soll_core::workspace::WorkspaceDiscovery;
use soll_core::ErrorCode;
use soll_discovery::MavenWorkspaceDiscovery;
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::{GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::SelectionTask;

mod kotlin_oss {
    use super::*;

    fn setup_petclinic() -> (RepoFixture, Vec<std::path::PathBuf>) {
        let (name, url, commit) = repos::SPRING_PETCLINIC;
        let fixture = RepoFixture::ensure(name, url, commit);
        let files = collect_kt_files(&fixture.root, &[]);
        assert!(
            !files.is_empty(),
            "expected .kt files in spring-petclinic, found none"
        );
        (fixture, files)
    }

    fn build_graph(
        fixture: &RepoFixture,
        files: &[std::path::PathBuf],
    ) -> (GraphBuildResult, soll_core::workspace::WorkspaceTopology) {
        let vfs = OsFs;
        let topology = MavenWorkspaceDiscovery
            .discover(&fixture.root, &vfs)
            .unwrap_or_else(|_| soll_core::workspace::WorkspaceTopology::empty());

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
            source_hash: None,
        };
        let (result, _timing) = plugin_pipeline_builder().build(&input, &mut ReducerCache::new());
        (result, topology)
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn discovers_kt_files() {
        let (_fixture, files) = setup_petclinic();
        assert!(
            files.len() >= 10,
            "expected ≥10 .kt files, found {}",
            files.len()
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn parser_extracts_imports() {
        let (fixture, files) = setup_petclinic();
        let (result, _) = build_graph(&fixture, &files);
        let files_with_imports = result
            .graph
            .nodes_by_path()
            .filter(|n| !result.graph.has_no_imports(n.file_id))
            .count();
        assert!(
            files_with_imports >= 3,
            "expected ≥3 files with resolved imports, found {}",
            files_with_imports
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn graph_has_nodes_for_all_kt_files() {
        let (fixture, files) = setup_petclinic();
        let (result, _) = build_graph(&fixture, &files);
        assert_eq!(result.graph.node_count(), files.len());
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn parse_errors_within_threshold() {
        let (fixture, files) = setup_petclinic();
        let (result, _) = build_graph(&fixture, &files);
        let parse_errors = result
            .diagnostics
            .diagnostics()
            .iter()
            .filter(|d| d.code == ErrorCode::ParseError)
            .count();
        assert!(
            parse_errors == 0,
            "expected 0 parse errors, got {}",
            parse_errors
        );
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn affected_set_is_pruned() {
        let (fixture, files) = setup_petclinic();
        let (result, _) = build_graph(&fixture, &files);
        let app_node = result
            .graph
            .nodes_by_path()
            .find(|n| n.path.as_str().ends_with("PetClinicApplication.kt"));

        if let Some(node) = app_node {
            let affected =
                AffectedSet::compute(&[node.file_id], &result.graph, SelectionTask::default());
            let fraction = affected.all_files().len() as f64 / files.len() as f64;
            assert!(
                fraction <= 0.5,
                "expected affected fraction ≤0.5, got {:.2} ({}/{})",
                fraction,
                affected.all_files().len(),
                files.len()
            );
        }
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn builds_within_time_budget() {
        let (fixture, files) = setup_petclinic();
        let start = Instant::now();
        let _ = build_graph(&fixture, &files);
        assert!(start.elapsed().as_secs() < 30);
    }

    #[test]
    #[ignore = "requires network or pre-cloned cache; run with --run-ignored=all"]
    fn parser_extracts_kotlin_package_annotations() {
        let (fixture, files) = setup_petclinic();
        let (result, _) = build_graph(&fixture, &files);
        let files_with_package: usize = result
            .parsed_files
            .values()
            .filter(|pf| pf.annotations.has(&soll_parser::kotlin::KOTLIN_PACKAGE))
            .count();
        assert!(
            files_with_package >= 10,
            "expected ≥10 files with kotlin.package annotation, found {}",
            files_with_package
        );
    }
}
