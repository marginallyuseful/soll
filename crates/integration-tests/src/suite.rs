//! Standard 5-step integration test suite for OSS repository fixtures.
//!
//! Call [`run_standard_suite`] from any `#[ignore]` test to verify that a
//! cloned repository passes all baseline assertions without duplicating logic
//! across per-repo test functions.

use std::path::{Path, PathBuf};
use std::time::Instant;

use filescope_core::workspace::WorkspaceDiscovery;
use filescope_core::FileId;
use filescope_graph::affected::AffectedSet;
use filescope_graph::build::GraphBuilder;
use filescope_resolver::pnpm_discovery::PnpmWorkspaceDiscovery;
use filescope_resolver::typescript::TypeScriptResolver;

use crate::harness::{RepoFixture, RepoSpec};

/// Runs the 5-step standard suite against `fixture` using `spec` as the expected values.
///
/// Steps:
/// 1. **Parse** — build the graph; assert zero `ParseError` diagnostics.
/// 2. **Workspace** — workspace discovery yields ≥ `spec.min_packages` packages.
/// 3. **Resolution sample** — if `spec.sampled_resolution` is `Some`, assert the named
///    import edge is present in the graph (skipped with a warning if the importer is absent).
/// 4. **Affected-set pruning** — `|affected(changed_file)| / |total_files|` ≤
///    `spec.max_affected_fraction` (skipped with a warning if the file is absent).
/// 5. **Performance** — graph build completed in ≤ `spec.max_build_secs` seconds.
pub fn run_standard_suite(fixture: &RepoFixture, spec: &RepoSpec) {
    let files = collect_ts_files(&fixture.root, spec.exclude_path_prefixes);
    assert!(
        !files.is_empty(),
        "[{}] expected .ts files in repo root, found none — check that the clone is present",
        fixture.name
    );

    // Discover the workspace topology once; capture package count before topology
    // is consumed by TypeScriptResolver.
    let topology = discover_workspace(&fixture.root);
    let package_count = topology.packages().len();

    let resolver = TypeScriptResolver::new(topology);

    // Build the graph and capture elapsed time (steps 1 + 5).
    let start = Instant::now();
    let result = GraphBuilder::new().build(&files, &resolver);
    let elapsed = start.elapsed();

    // Step 1: zero parse errors.
    let parse_errors: Vec<_> = result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|d| d.code == filescope_core::ErrorCode::ParseError)
        .collect();

    assert!(
        parse_errors.is_empty(),
        "[{}] expected zero ParseErrors, got {}:\n{:#?}",
        fixture.name,
        parse_errors.len(),
        parse_errors.iter().map(|d| &d.message).collect::<Vec<_>>()
    );

    // Step 2: workspace package count.
    assert!(
        package_count >= spec.min_packages,
        "[{}] expected ≥{} workspace packages, discovered {}",
        fixture.name,
        spec.min_packages,
        package_count
    );

    // Step 3: cross-package resolution sample.
    if let Some((importer_rel, expected_rel)) = spec.sampled_resolution {
        let importer_path = fixture.root.join(importer_rel);
        let importer_id = result
            .interner
            .lookup(importer_path.to_string_lossy().as_ref())
            .map(FileId::new);

        if let Some(from_id) = importer_id {
            let expected_path = fixture.root.join(expected_rel);
            let expected_id = result
                .interner
                .lookup(expected_path.to_string_lossy().as_ref())
                .map(FileId::new);

            if let Some(to_id) = expected_id {
                let edge_exists = result.graph.imports(from_id).iter().any(|e| e.to == to_id);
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
    let changed_id = result
        .interner
        .lookup(changed_path.to_string_lossy().as_ref())
        .map(FileId::new);

    if let Some(id) = changed_id {
        let affected = AffectedSet::compute(&[id], &result.graph);
        let affected_count = affected.all_files().len();
        let total = files.len();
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
        elapsed.as_secs() < spec.max_build_secs,
        "[{}] graph build took {}ms, expected <{}s",
        fixture.name,
        elapsed.as_millis(),
        spec.max_build_secs
    );
}

/// Collects all `.ts` source files (excluding `.d.ts`) under `root`.
///
/// Skips `node_modules`, `dist`, and `.git` directories.  Files whose path
/// relative to `root` starts with any entry in `exclude_prefixes` are also
/// skipped — use this for auto-generated subtrees that contain intentionally
/// invalid TypeScript.  Does not collect `.tsx` files because the current
/// parser uses `LANGUAGE_TYPESCRIPT` (not `LANGUAGE_TSX`); including `.tsx`
/// would produce parse errors.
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
            if ext == "ts" && !path.to_string_lossy().ends_with(".d.ts") {
                out.push(path);
            }
        }
    }
}

/// Discovers the pnpm workspace topology rooted at `root`.
///
/// Falls back to an empty topology (single implicit root package) when
/// discovery fails so that graph building can proceed regardless.
pub fn discover_workspace(root: &Path) -> filescope_core::workspace::WorkspaceTopology {
    let discovery = PnpmWorkspaceDiscovery::new();
    match discovery.discover(root) {
        Ok(topology) => topology,
        Err(_) => filescope_core::workspace::WorkspaceTopology::new(root.to_path_buf(), vec![]),
    }
}
