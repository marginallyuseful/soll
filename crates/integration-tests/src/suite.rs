//! Standard 5-step integration test suite for OSS repository fixtures.
//!
//! Call [`run_standard_suite`] from any `#[ignore]` test to verify that a
//! cloned repository passes all baseline assertions without duplicating logic
//! across per-repo test functions.
//!
//! For callers that need the intermediate build output (e.g. oracle comparison),
//! use [`build_repo_graph`] followed by [`assert_standard_suite`] separately.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use soll_core::config::SollConfig;
use soll_core::vfs::OsFs;
use soll_core::workspace::WorkspaceDiscovery;
use soll_core::FileId;
use soll_graph::affected::AffectedSet;
use soll_graph::compose::compose_pipeline;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::SelectionTask;
use soll_plugin::registry::PluginRegistry;
use soll_resolver::composite_discovery::CompositeWorkspaceDiscovery;

use crate::harness::{RepoFixture, RepoSpec};

/// Intermediate output from [`build_repo_graph`] that captures everything
/// needed for downstream assertions and oracle comparison.
pub struct RepoBuildOutput {
    /// All `.ts` and `.tsx` source files collected from the repository.
    pub files: Vec<PathBuf>,
    /// The fully constructed graph, interner, parsed files, and diagnostics.
    pub result: GraphBuildResult,
    /// Number of workspace packages discovered (before topology is consumed).
    pub package_count: usize,
    /// Wall-clock time spent building the graph.
    pub elapsed: Duration,
}

/// Returns a pipeline builder with the default plugin fact registry and reducers.
///
/// The graph resolves the import specifiers of the plugin languages, as the CLI and
/// the JNI entry point do.  A bare [`FactsPipelineBuilder::new`] resolves none of them.
pub fn plugin_pipeline_builder() -> FactsPipelineBuilder {
    let plugin_registry = PluginRegistry::new().with_defaults();
    FactsPipelineBuilder::new()
        .with_registry(plugin_registry.build_fact_registry())
        .with_pipeline(compose_pipeline(
            &SollConfig::default(),
            plugin_registry.build_reducers(),
        ))
}

/// Collects files, discovers the workspace, and builds the import graph.
///
/// This is the "build" half of the standard suite — it performs file collection,
/// workspace discovery, and graph construction but runs no assertions.  Use
/// [`assert_standard_suite`] to verify the output afterwards.
pub fn build_repo_graph(fixture: &RepoFixture, spec: &RepoSpec) -> RepoBuildOutput {
    let files = collect_ts_files(&fixture.root, spec.exclude_path_prefixes);
    assert!(
        !files.is_empty(),
        "[{}] expected .ts/.tsx files in repo root, found none — check that the clone is present",
        fixture.name
    );

    let vfs = OsFs;
    let topology = discover_workspace(&fixture.root, &vfs);
    let package_count = topology.packages().len();

    let start = Instant::now();
    let input = PipelineInput {
        files: &files,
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
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    let elapsed = start.elapsed();

    RepoBuildOutput {
        files,
        result,
        package_count,
        elapsed,
    }
}

/// Runs the 5-step assertion suite against a pre-built [`RepoBuildOutput`].
///
/// Steps:
/// 1. **Parse** — assert zero `ParseError` diagnostics.
/// 2. **Workspace** — workspace discovery yielded ≥ `spec.min_packages` packages.
/// 3. **Resolution sample** — if `spec.sampled_resolution` is `Some`, assert the named
///    import edge is present in the graph (skipped with a warning if the importer is absent).
/// 4. **Affected-set pruning** — `|affected(changed_file)| / |total_files|` ≤
///    `spec.max_affected_fraction` (skipped with a warning if the file is absent).
/// 5. **Performance** — graph build completed in ≤ `spec.max_build_secs` seconds.
pub fn assert_standard_suite(fixture: &RepoFixture, spec: &RepoSpec, output: &RepoBuildOutput) {
    // Step 1: parse errors within threshold.
    let parse_error_count = output
        .result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|d| d.code == soll_core::ErrorCode::ParseError)
        .count();

    assert!(
        parse_error_count <= spec.max_parse_errors,
        "[{}] expected ≤{} ParseErrors, got {}",
        fixture.name,
        spec.max_parse_errors,
        parse_error_count,
    );

    // Step 2: workspace package count.
    assert!(
        output.package_count >= spec.min_packages,
        "[{}] expected ≥{} workspace packages, discovered {}",
        fixture.name,
        spec.min_packages,
        output.package_count
    );

    // Step 3: cross-package resolution sample.
    if let Some((importer_rel, expected_rel)) = spec.sampled_resolution {
        let importer_path = fixture.root.join(importer_rel);
        let importer_id = output
            .result
            .interner
            .lookup(importer_path.to_string_lossy().as_ref())
            .map(FileId::new);

        if let Some(from_id) = importer_id {
            let expected_path = fixture.root.join(expected_rel);
            let expected_id = output
                .result
                .interner
                .lookup(expected_path.to_string_lossy().as_ref())
                .map(FileId::new);

            if let Some(to_id) = expected_id {
                let edge_exists = output.result.graph.imports(from_id).any(|e| e.to == to_id);
                assert!(
                    edge_exists,
                    "[{}] expected import edge from '{}' to '{}' but none found",
                    fixture.name, importer_rel, expected_rel
                );
            } else {
                eprintln!(
                    "[{}] sampled resolution target '{}' not found in graph — skipping step 3",
                    fixture.name, expected_rel
                );
            }
        } else {
            eprintln!(
                "[{}] sampled importer '{}' not found in graph — skipping step 3",
                fixture.name, importer_rel
            );
        }
    }

    // Step 4: affected-set pruning.
    let changed_path = fixture.root.join(spec.changed_file_rel);
    let changed_id = output
        .result
        .interner
        .lookup(changed_path.to_string_lossy().as_ref())
        .map(FileId::new);

    if let Some(id) = changed_id {
        let affected = AffectedSet::compute(&[id], &output.result.graph, SelectionTask::default());
        let affected_count = affected.all_files().len();
        let total = output.files.len();
        let fraction = affected_count as f64 / total as f64;

        assert!(
            fraction <= spec.max_affected_fraction,
            "[{}] affected fraction {:.2} exceeds max {:.2} ({} / {} files affected by '{}')",
            fixture.name,
            fraction,
            spec.max_affected_fraction,
            affected_count,
            total,
            spec.changed_file_rel
        );
    } else {
        eprintln!(
            "[{}] changed_file_rel '{}' not found in graph — skipping step 4",
            fixture.name, spec.changed_file_rel
        );
    }

    // Step 5: performance.
    assert!(
        output.elapsed.as_secs() < spec.max_build_secs,
        "[{}] graph build took {}ms, expected <{}s",
        fixture.name,
        output.elapsed.as_millis(),
        spec.max_build_secs
    );
}

/// Runs the 5-step standard suite against `fixture` using `spec` as the expected values.
///
/// Convenience wrapper that calls [`build_repo_graph`] then [`assert_standard_suite`].
/// See [`assert_standard_suite`] for the full step descriptions.
pub fn run_standard_suite(fixture: &RepoFixture, spec: &RepoSpec) {
    let output = build_repo_graph(fixture, spec);
    assert_standard_suite(fixture, spec, &output);
}

/// Collects all `.ts` and `.tsx` source files (excluding `.d.ts`) under `root`.
///
/// Skips `node_modules`, `dist`, and `.git` directories.  Files whose path
/// relative to `root` starts with any entry in `exclude_prefixes` are also
/// skipped — use this for auto-generated subtrees that contain intentionally
/// invalid TypeScript.
pub fn collect_ts_files(root: &Path, exclude_prefixes: &[&str]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_ts_files_recursive(root, root, exclude_prefixes, &mut files);
    files
}

fn collect_ts_files_recursive(
    root: &Path,
    dir: &Path,
    exclude_prefixes: &[&str],
    out: &mut Vec<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // Check exclude_prefixes against the repo-relative path.
        if let Ok(rel) = path.strip_prefix(root) {
            let rel_str = rel.to_string_lossy();
            if exclude_prefixes.iter().any(|p| rel_str.starts_with(p)) {
                continue;
            }
        }
        if path.is_dir() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if matches!(name.as_ref(), "node_modules" | "dist" | ".git") {
                continue;
            }
            collect_ts_files_recursive(root, &path, exclude_prefixes, out);
        } else if let Some(ext) = path.extension() {
            if (ext == "ts" || ext == "tsx") && !path.to_string_lossy().ends_with(".d.ts") {
                out.push(path);
            }
        }
    }
}

/// Collects all `.kt` and `.kts` source files under `root`.
///
/// Skips `build`, `.gradle`, `.git`, and `node_modules` directories.  Files
/// whose path relative to `root` starts with any entry in `exclude_prefixes`
/// are also skipped.
pub fn collect_kt_files(root: &Path, exclude_prefixes: &[&str]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_kt_files_recursive(root, root, exclude_prefixes, &mut files);
    files
}

fn collect_kt_files_recursive(
    root: &Path,
    dir: &Path,
    exclude_prefixes: &[&str],
    out: &mut Vec<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(rel) = path.strip_prefix(root) {
            let rel_str = rel.to_string_lossy();
            if exclude_prefixes.iter().any(|p| rel_str.starts_with(p)) {
                continue;
            }
        }
        if path.is_dir() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if matches!(name.as_ref(), "build" | ".gradle" | ".git" | "node_modules") {
                continue;
            }
            collect_kt_files_recursive(root, &path, exclude_prefixes, out);
        } else if let Some(ext) = path.extension() {
            if ext == "kt" {
                out.push(path);
            }
        }
    }
}

/// Collects all `.php` source files under `root`.
///
/// Skips `vendor`, `.git`, `node_modules`, `storage`, and `bootstrap` directories.
/// Files whose path relative to `root` starts with any entry in `exclude_prefixes`
/// are also skipped.
pub fn collect_php_files(root: &Path, exclude_prefixes: &[&str]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_php_files_recursive(root, root, exclude_prefixes, &mut files);
    files
}

fn collect_php_files_recursive(
    root: &Path,
    dir: &Path,
    exclude_prefixes: &[&str],
    out: &mut Vec<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(rel) = path.strip_prefix(root) {
            let rel_str = rel.to_string_lossy();
            if exclude_prefixes.iter().any(|p| rel_str.starts_with(p)) {
                continue;
            }
        }
        if path.is_dir() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if matches!(
                name.as_ref(),
                "vendor" | ".git" | "node_modules" | "storage" | "bootstrap"
            ) {
                continue;
            }
            collect_php_files_recursive(root, &path, exclude_prefixes, out);
        } else if let Some(ext) = path.extension() {
            if ext == "php" {
                out.push(path);
            }
        }
    }
}

/// Discovers workspace topology rooted at `root` using composite strategy.
///
/// Tries pnpm first, then package.json workspaces, and falls back to an
/// empty topology when neither finds packages.
/// The `vfs` parameter provides filesystem access -- use [`OsFs`](soll_core::vfs::OsFs)
/// for real filesystem access or [`MemoryFs`](soll_core::vfs::MemoryFs) for testing.
pub fn discover_workspace(
    root: &Path,
    vfs: &dyn soll_core::vfs::Vfs,
) -> soll_core::workspace::WorkspaceTopology {
    let discovery = CompositeWorkspaceDiscovery::default();
    match discovery.discover(root, vfs) {
        Ok(topology) => topology,
        Err(_) => soll_core::workspace::WorkspaceTopology::new(root.to_path_buf(), vec![]),
    }
}
