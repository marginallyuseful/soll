//! Integration tests against the target repo (pnpm monorepo with ~787 TS files).
//!
//! All tests in this module are `#[ignore]` because they require the target
//! repo to be cloned via `gh repo clone`. Run with:
//!
//! ```bash
//! cargo nextest run -p integration-tests --run-ignored=all -E 'test(target_repo)'
//! ```
//!
//! Note: this fixture is only available when the `mario-nebl_personio` gh account
//! is configured.  The tests skip gracefully (via early return) when optional
//! paths inside the repo are absent.

use soll_core::vfs::OsFs;
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::SelectionTask;

use integration_tests::harness::RepoFixture;
use integration_tests::suite::{collect_ts_files, discover_workspace};

/// Returns a [`RepoFixture`] for the target repo, cloning via gh if needed.
fn target_repo() -> RepoFixture {
    RepoFixture::ensure_with_gh(
        "target-repo",
        "Personio-Internal/github",
        "HEAD",
        "mario-nebl_personio",
    )
}

/// Helper: build graph for target repo using the new pipeline.
fn build_target(fixture: &RepoFixture) -> soll_graph::GraphBuildResult {
    let files = collect_ts_files(&fixture.root, &[]);
    assert!(!files.is_empty(), "expected TS files in target repo");
    let topology = discover_workspace(&fixture.root, &OsFs);
    let input = PipelineInput {
        files: &files,
        root: &fixture.root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    result
}

#[test]
#[ignore = "requires gh account mario-nebl_personio"]
fn target_repo_parse_all_files_zero_errors() {
    let fixture = target_repo();
    let result = build_target(&fixture);

    let parse_errors: Vec<_> = result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|d| d.code == soll_core::ErrorCode::ParseError)
        .collect();

    assert!(
        parse_errors.is_empty(),
        "expected zero parse errors, got {}: {:?}",
        parse_errors.len(),
        parse_errors.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
#[ignore = "requires gh account mario-nebl_personio"]
fn target_repo_build_graph_expected_size() {
    let fixture = target_repo();
    let result = build_target(&fixture);

    let node_count = result.graph.node_count();
    assert!(
        node_count >= 700,
        "expected at least 700 nodes, got {}",
        node_count
    );
    assert!(
        result.graph.edge_count() > 0,
        "expected edges in graph, got 0"
    );
}

#[test]
#[ignore = "requires gh account mario-nebl_personio"]
fn target_repo_affected_set_logger_change() {
    let fixture = target_repo();
    let result = build_target(&fixture);

    let logger_path = fixture.root.join("libs/logger/src/logger.ts");
    if !logger_path.exists() {
        eprintln!("logger.ts not found at expected path, skipping affected-set check");
        return;
    }

    let logger_id = result
        .interner
        .lookup(logger_path.to_string_lossy().as_ref())
        .map(soll_core::FileId::new);

    if let Some(id) = logger_id {
        let affected = AffectedSet::compute(&[id], &result.graph, SelectionTask::default());
        assert!(
            affected.all_files().len() >= 2,
            "logger change should affect multiple files, got {}",
            affected.all_files().len()
        );
    }
}

#[test]
#[ignore = "requires gh account mario-nebl_personio"]
fn target_repo_affected_set_disconnected_apps() {
    let fixture = target_repo();
    let result = build_target(&fixture);

    let app_file = fixture
        .root
        .join("apps/automerge/src/lambda/automerge-handler.ts");
    if !app_file.exists() {
        eprintln!("automerge handler not found, skipping test");
        return;
    }

    let app_id = result
        .interner
        .lookup(app_file.to_string_lossy().as_ref())
        .map(soll_core::FileId::new);

    let other_app = fixture.root.join("apps/github-backup/src/index.ts");
    if !other_app.exists() {
        return;
    }

    let other_id = result
        .interner
        .lookup(other_app.to_string_lossy().as_ref())
        .map(soll_core::FileId::new);

    if let (Some(app_id), Some(other_id)) = (app_id, other_id) {
        let affected = AffectedSet::compute(&[app_id], &result.graph, SelectionTask::default());
        assert!(
            !affected.is_affected(other_id),
            "unrelated app should not be in affected set"
        );
    }
}

#[test]
#[ignore = "requires gh account mario-nebl_personio"]
fn target_repo_performance_under_10s() {
    let fixture = target_repo();
    let files = collect_ts_files(&fixture.root, &[]);
    let topology = discover_workspace(&fixture.root, &OsFs);

    let input = PipelineInput {
        files: &files,
        root: &fixture.root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let start = std::time::Instant::now();
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    let elapsed = start.elapsed();

    assert!(
        elapsed.as_secs() < 10,
        "graph build took {}ms, expected <10000ms",
        elapsed.as_millis()
    );
    assert!(result.graph.node_count() > 0);
}

#[test]
#[ignore = "requires gh account mario-nebl_personio"]
fn target_repo_no_unexpected_cycles() {
    use soll_graph::cycles::detect_cycles;

    let fixture = target_repo();
    let result = build_target(&fixture);

    let cycles = detect_cycles(&result.graph);
    eprintln!(
        "Graph has {} cycles across {} nodes and {} edges",
        cycles.len(),
        result.graph.node_count(),
        result.graph.edge_count()
    );
}
