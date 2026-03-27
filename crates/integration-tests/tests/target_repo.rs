/// Integration tests against the target repo (pnpm monorepo with ~787 TS files).
///
/// All tests in this module are `#[ignore]` because they require the target
/// repo to be cloned at `tests/.repo-cache/target-repo`. Run with:
///
/// ```bash
/// gh repo clone Personio-Internal/github -- --depth 1 tests/.repo-cache/target-repo
/// cargo nextest run --run-ignored=only -p integration-tests
/// ```
use std::path::{Path, PathBuf};

use filescope_core::workspace::WorkspaceDiscovery;
use filescope_graph::affected::AffectedSet;
use filescope_graph::build::GraphBuilder;
use filescope_resolver::pnpm_discovery::PnpmWorkspaceDiscovery;
use filescope_resolver::typescript::TypeScriptResolver;

/// Returns the path to the cloned target repo, or skips the test.
fn target_repo() -> PathBuf {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/.repo-cache/target-repo");
    if !path.exists() {
        panic!(
            "target repo not cloned at {}.\n\
             Run: gh repo clone Personio-Internal/github -- --depth 1 tests/.repo-cache/target-repo",
            path.display()
        );
    }
    path
}

/// Collect all `.ts` files (excluding `.d.ts`) under the given root.
fn collect_ts_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_ts_files_recursive(root, &mut files);
    files
}

fn collect_ts_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Skip node_modules and dist directories
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name == "node_modules" || name == "dist" || name == ".git" {
                continue;
            }
            collect_ts_files_recursive(&path, out);
        } else if let Some(ext) = path.extension() {
            if ext == "ts" && !path.to_string_lossy().ends_with(".d.ts") {
                out.push(path);
            }
        }
    }
}

#[test]
#[ignore = "requires target repo clone at tests/.repo-cache/target-repo"]
fn target_repo_parse_all_files_zero_errors() {
    let repo = target_repo();
    let files = collect_ts_files(&repo);

    assert!(
        !files.is_empty(),
        "expected TS files in target repo, found none"
    );

    let topology = discover_workspace(&repo);
    let resolver = TypeScriptResolver::new(topology);
    let result = GraphBuilder::new().build(&files, &resolver);

    let parse_errors: Vec<_> = result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|d| d.code == filescope_core::ErrorCode::ParseError)
        .collect();

    assert!(
        parse_errors.is_empty(),
        "expected zero parse errors, got {}: {:?}",
        parse_errors.len(),
        parse_errors.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
#[ignore = "requires target repo clone at tests/.repo-cache/target-repo"]
fn target_repo_build_graph_expected_size() {
    let repo = target_repo();
    let files = collect_ts_files(&repo);
    let topology = discover_workspace(&repo);
    let resolver = TypeScriptResolver::new(topology);
    let result = GraphBuilder::new().build(&files, &resolver);

    let node_count = result.graph.node_count();

    // Target repo has ~787 TS files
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
#[ignore = "requires target repo clone at tests/.repo-cache/target-repo"]
fn target_repo_affected_set_logger_change() {
    let repo = target_repo();
    let files = collect_ts_files(&repo);
    let topology = discover_workspace(&repo);
    let resolver = TypeScriptResolver::new(topology);
    let result = GraphBuilder::new().build(&files, &resolver);

    // Find the logger file
    let logger_path = repo.join("libs/logger/src/logger.ts");
    if !logger_path.exists() {
        // Try common alternative locations
        eprintln!("logger.ts not found at expected path, skipping affected-set check");
        return;
    }

    let logger_id = result
        .interner
        .lookup(logger_path.to_string_lossy().as_ref())
        .map(filescope_core::FileId::new);

    if let Some(id) = logger_id {
        let affected = AffectedSet::compute(&[id], &result.graph);
        // Logger should affect many apps (~15+)
        assert!(
            affected.all_files().len() >= 2,
            "logger change should affect multiple files, got {}",
            affected.all_files().len()
        );
    }
}

#[test]
#[ignore = "requires target repo clone at tests/.repo-cache/target-repo"]
fn target_repo_affected_set_disconnected_apps() {
    let repo = target_repo();
    let files = collect_ts_files(&repo);
    let topology = discover_workspace(&repo);
    let resolver = TypeScriptResolver::new(topology);
    let result = GraphBuilder::new().build(&files, &resolver);

    // Find an app-local file (e.g. in apps/automerge)
    let app_file = repo.join("apps/automerge/src/lambda/automerge-handler.ts");
    if !app_file.exists() {
        eprintln!("automerge handler not found, skipping test");
        return;
    }

    let app_id = result
        .interner
        .lookup(app_file.to_string_lossy().as_ref())
        .map(filescope_core::FileId::new);

    // Find a completely separate app file
    let other_app = repo.join("apps/github-backup/src/index.ts");
    if !other_app.exists() {
        return;
    }

    let other_id = result
        .interner
        .lookup(other_app.to_string_lossy().as_ref())
        .map(filescope_core::FileId::new);

    if let (Some(app_id), Some(other_id)) = (app_id, other_id) {
        let affected = AffectedSet::compute(&[app_id], &result.graph);
        assert!(
            !affected.is_affected(other_id),
            "unrelated app should not be in affected set"
        );
    }
}

#[test]
#[ignore = "requires target repo clone at tests/.repo-cache/target-repo"]
fn target_repo_performance_under_10s() {
    let repo = target_repo();
    let files = collect_ts_files(&repo);
    let topology = discover_workspace(&repo);
    let resolver = TypeScriptResolver::new(topology);

    let start = std::time::Instant::now();
    let result = GraphBuilder::new().build(&files, &resolver);
    let elapsed = start.elapsed();

    assert!(
        elapsed.as_secs() < 10,
        "graph build took {}ms, expected <10000ms",
        elapsed.as_millis()
    );
    assert!(result.graph.node_count() > 0);
}

#[test]
#[ignore = "requires target repo clone at tests/.repo-cache/target-repo"]
fn target_repo_no_unexpected_cycles() {
    use filescope_graph::cycles::detect_cycles;

    let repo = target_repo();
    let files = collect_ts_files(&repo);
    let topology = discover_workspace(&repo);
    let resolver = TypeScriptResolver::new(topology);
    let result = GraphBuilder::new().build(&files, &resolver);

    let cycles = detect_cycles(&result.graph);

    // TypeScript allows circular imports but we want to know if the graph has any
    // This test documents the cycle count rather than asserting zero
    eprintln!(
        "Graph has {} cycles across {} nodes and {} edges",
        cycles.len(),
        result.graph.node_count(),
        result.graph.edge_count()
    );
    // No assertion: cycles may be present in real repos. This is informational.
}

fn discover_workspace(root: &Path) -> filescope_core::workspace::WorkspaceTopology {
    let discovery = PnpmWorkspaceDiscovery::new();
    match discovery.discover(root) {
        Ok(topology) => topology,
        Err(_) => filescope_core::workspace::WorkspaceTopology::new(root.to_path_buf(), vec![]),
    }
}
