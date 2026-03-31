//! Ad-hoc repository checking via `cargo xtask check-repo`.
//!
//! Runs the standard integration test suite against an arbitrary repository
//! specified entirely through CLI flags, then optionally compares filescope's
//! import graph against the TypeScript compiler's ground truth (tsc-oracle).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

use clap::Args;
use filescope_core::FileId;
use filescope_graph::affected::AffectedSet;
use integration_tests::harness::{RepoFixture, RepoSpec};
use integration_tests::suite::{assert_standard_suite, build_repo_graph, RepoBuildOutput};

/// Run the standard integration test suite against an arbitrary git repository.
///
/// Accepts all `RepoSpec` fields as CLI flags so that any repo (including
/// private ones) can be tested without modifying source code.
#[derive(Args)]
pub struct CheckRepoArgs {
    /// Git HTTPS URL of the repository to clone and test.
    #[arg(long)]
    url: String,

    /// Short name used as the cache directory slug.  Derived from the URL's
    /// last path segment when omitted.
    #[arg(long)]
    name: Option<String>,

    /// Commit SHA or branch ref to pin the clone to.
    #[arg(long, default_value = "main")]
    commit: String,

    /// Relative path (from repo root) of the file to use as the changed seed
    /// for affected-set pruning.
    #[arg(long)]
    changed_file: String,

    /// Minimum number of workspace packages that must be discovered.
    #[arg(long, default_value_t = 0)]
    min_packages: usize,

    /// Maximum fraction of total files allowed in the affected set.
    #[arg(long, default_value_t = 0.9)]
    max_affected_fraction: f64,

    /// Maximum seconds allowed for the full graph build.
    #[arg(long, default_value_t = 60)]
    max_build_secs: u64,

    /// Maximum number of parse errors to tolerate (tree-sitter grammar limitations).
    #[arg(long, default_value_t = 0)]
    max_parse_errors: usize,

    /// Relative path prefixes to exclude from file collection (repeatable).
    #[arg(long)]
    exclude_prefix: Vec<String>,
}

/// Derives a short name from a git URL by taking the last path segment.
///
/// For example, `https://github.com/Effect-TS/effect` yields `"effect"`.
fn name_from_url(url: &str) -> String {
    url.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("repo")
        .trim_end_matches(".git")
        .to_string()
}

/// JSON output contract from `tools/tsc-oracle.ts`.
#[derive(serde::Deserialize)]
struct OracleOutput {
    /// Forward edges: source → sorted list of targets (all repo-root-relative).
    edges: BTreeMap<String, Vec<String>>,
    /// Files affected by the changed file (BFS on reverse edges).
    affected: Vec<String>,
}

/// Extracts filescope's forward edges as repo-root-relative path strings.
///
/// Only includes edges where both source and target are within `root`.
fn extract_filescope_edges(
    output: &RepoBuildOutput,
    root: &std::path::Path,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for node in output.result.graph.nodes() {
        let from_path = node.file_id.resolve(&output.result.interner);
        let Some(from_rel) = strip_root(from_path, root) else {
            continue;
        };

        let targets: BTreeSet<String> = output
            .result
            .graph
            .imports(node.file_id)
            .iter()
            .filter_map(|e| {
                let to_path = e.to.resolve(&output.result.interner);
                strip_root(to_path, root)
            })
            .collect();

        edges.insert(from_rel, targets);
    }

    edges
}

/// Extracts the affected set for `changed_file_rel` as repo-root-relative strings.
fn extract_filescope_affected(
    output: &RepoBuildOutput,
    root: &std::path::Path,
    changed_file_rel: &str,
) -> BTreeSet<String> {
    let changed_path = root.join(changed_file_rel);
    let changed_id = output
        .result
        .interner
        .lookup(changed_path.to_string_lossy().as_ref())
        .map(FileId::new);

    match changed_id {
        Some(id) => {
            let affected = AffectedSet::compute(&[id], &output.result.graph);
            affected
                .all_files()
                .iter()
                .filter_map(|fid| {
                    let path = fid.resolve(&output.result.interner);
                    strip_root(path, root)
                })
                .collect()
        }
        None => BTreeSet::new(),
    }
}

/// Strips `root` from an absolute path, returning a repo-root-relative string.
///
/// Returns `None` if the path is not under `root`.
fn strip_root(path: &str, root: &std::path::Path) -> Option<String> {
    let p = PathBuf::from(path);
    p.strip_prefix(root)
        .ok()
        .map(|r| r.to_string_lossy().to_string())
}

/// Locates the workspace root directory (parent of `crates/`).
fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // crates/xtask -> workspace root is ../../
    manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("could not determine workspace root from CARGO_MANIFEST_DIR")
        .to_path_buf()
}

/// Spawns the tsc-oracle CLI via `node dist/cli.js` and parses its JSON output.
///
/// Uses the pre-built `packages/tsc-oracle/dist/cli.js` artifact. Run
/// `pnpm --filter @file-scopr/tsc-oracle build` to rebuild after source changes.
fn run_oracle(
    root: &std::path::Path,
    changed_file_rel: &str,
    exclude_prefixes: &[&str],
) -> Result<OracleOutput, String> {
    let ws = workspace_root();
    let oracle_cli = ws.join("packages/tsc-oracle/dist/cli.js");

    if !oracle_cli.exists() {
        return Err(format!(
            "tsc-oracle dist not found at {}; run `pnpm --filter @file-scopr/tsc-oracle build`",
            oracle_cli.display()
        ));
    }

    let mut cmd = Command::new("node");
    cmd.arg(&oracle_cli);
    cmd.args(["--root", &root.to_string_lossy()]);
    cmd.args(["--changed", changed_file_rel]);

    for prefix in exclude_prefixes {
        cmd.args(["--exclude-prefix", prefix]);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("failed to spawn ts-node: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "tsc-oracle exited with {}: {stderr}",
            output.status
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str::<OracleOutput>(&stdout)
        .map_err(|e| format!("failed to parse oracle JSON: {e}"))
}

/// Compares filescope edges against oracle edges and prints a diff report.
///
/// Returns `Err` if the oracle has edges that filescope is missing (false negatives).
/// Extra edges in filescope (false positives / conservative) are reported but not fatal.
fn compare_edges(
    filescope: &BTreeMap<String, BTreeSet<String>>,
    oracle: &BTreeMap<String, Vec<String>>,
) -> Result<(), String> {
    let mut missing_count = 0usize;
    let mut extra_count = 0usize;

    for (source, oracle_targets) in oracle {
        let oracle_set: BTreeSet<&str> = oracle_targets.iter().map(|s| s.as_str()).collect();
        let filescope_set: BTreeSet<&str> = filescope
            .get(source)
            .map(|s| s.iter().map(|t| t.as_str()).collect())
            .unwrap_or_default();

        for &target in &oracle_set {
            if !filescope_set.contains(target) {
                if missing_count < 20 {
                    eprintln!("  MISSING edge: {source} → {target}");
                }
                missing_count += 1;
            }
        }

        for &target in &filescope_set {
            if !oracle_set.contains(target) {
                if extra_count < 20 {
                    eprintln!("  EXTRA edge: {source} → {target}");
                }
                extra_count += 1;
            }
        }
    }

    eprintln!("Edge comparison: {missing_count} missing, {extra_count} extra (conservative)");

    if missing_count > 0 {
        Err(format!(
            "filescope is missing {missing_count} edges that the oracle found"
        ))
    } else {
        Ok(())
    }
}

/// Compares filescope affected set against oracle affected set.
///
/// Returns `Err` if oracle has files that filescope missed (false negatives).
/// Extra files in filescope (conservative) are OK.
fn compare_affected(filescope: &BTreeSet<String>, oracle_vec: &[String]) -> Result<(), String> {
    let oracle: BTreeSet<&str> = oracle_vec.iter().map(|s| s.as_str()).collect();
    let filescope_ref: BTreeSet<&str> = filescope.iter().map(|s| s.as_str()).collect();

    let missing: Vec<&&str> = oracle.difference(&filescope_ref).collect();
    let extra: Vec<&&str> = filescope_ref.difference(&oracle).collect();

    if !missing.is_empty() {
        for f in missing.iter().take(20) {
            eprintln!("  MISSING affected: {f}");
        }
    }
    if !extra.is_empty() {
        for f in extra.iter().take(10) {
            eprintln!("  EXTRA affected (conservative): {f}");
        }
        if extra.len() > 10 {
            eprintln!("  ... and {} more extra affected files", extra.len() - 10);
        }
    }

    eprintln!(
        "Affected comparison: {} missing, {} extra (conservative)",
        missing.len(),
        extra.len()
    );

    if !missing.is_empty() {
        Err(format!(
            "filescope missed {} affected files that the oracle found",
            missing.len()
        ))
    } else {
        Ok(())
    }
}

/// Runs the standard integration suite and oracle comparison against the repo
/// described by `args`.
///
/// 1. Builds the graph via [`build_repo_graph`].
/// 2. Runs the 5-step assertion suite via [`assert_standard_suite`].
/// 3. Spawns the tsc-oracle Deno script.
/// 4. Compares edges and affected sets — hard-fails on missing edges or
///    affected files (false negatives).
pub fn run(args: CheckRepoArgs) -> Result<(), String> {
    let name = args.name.unwrap_or_else(|| name_from_url(&args.url));

    // Leak owned strings into &'static str — this is a short-lived CLI process.
    let name: &'static str = Box::leak(name.into_boxed_str());
    let url: &'static str = Box::leak(args.url.into_boxed_str());
    let commit: &'static str = Box::leak(args.commit.into_boxed_str());
    let changed_file: &'static str = Box::leak(args.changed_file.into_boxed_str());

    let exclude_prefixes: Vec<&'static str> = args
        .exclude_prefix
        .into_iter()
        .map(|s| -> &'static str { Box::leak(s.into_boxed_str()) })
        .collect();
    let exclude_prefixes: &'static [&'static str] = Box::leak(exclude_prefixes.into_boxed_slice());

    let fixture = RepoFixture::ensure(name, url, commit);

    let spec = RepoSpec {
        min_packages: args.min_packages,
        sampled_resolution: None,
        changed_file_rel: changed_file,
        max_affected_fraction: args.max_affected_fraction,
        max_build_secs: args.max_build_secs,
        max_parse_errors: args.max_parse_errors,
        exclude_path_prefixes: exclude_prefixes,
    };

    // Step 1: build the graph.
    eprintln!("[{name}] Building import graph...");
    let output = build_repo_graph(&fixture, &spec);

    // Step 2: run standard assertions.
    eprintln!("[{name}] Running standard suite assertions...");
    assert_standard_suite(&fixture, &spec, &output);

    // Step 3: extract filescope edges and affected set.
    let fs_edges = extract_filescope_edges(&output, &fixture.root);
    let fs_affected = extract_filescope_affected(&output, &fixture.root, changed_file);

    eprintln!(
        "[{name}] Filescope: {} files, {} edge sources, {} affected",
        output.files.len(),
        fs_edges.len(),
        fs_affected.len()
    );

    // Step 4: run oracle.
    eprintln!("[{name}] Running tsc-oracle...");
    let oracle = run_oracle(&fixture.root, changed_file, exclude_prefixes)?;

    eprintln!(
        "[{name}] Oracle: {} files, {} edge sources, {} affected",
        oracle.affected.len() + oracle.edges.len() - oracle.edges.len(), // just files count
        oracle.edges.len(),
        oracle.affected.len()
    );

    // Step 5: compare edges.
    eprintln!("[{name}] Comparing edges...");
    compare_edges(&fs_edges, &oracle.edges)?;

    // Step 6: compare affected sets.
    eprintln!("[{name}] Comparing affected sets...");
    compare_affected(&fs_affected, &oracle.affected)?;

    eprintln!("[{name}] Oracle comparison passed!");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use super::{compare_affected, compare_edges, name_from_url, strip_root};

    // ── name_from_url ────────────────────────────────────────────────────────

    /// Kills `replace name_from_url -> String with String::new()` and
    /// `replace name_from_url -> String with "xyzzy".into()`.
    #[test]
    fn name_from_url_extracts_last_path_segment() {
        assert_eq!(
            name_from_url("https://github.com/Effect-TS/effect"),
            "effect"
        );
    }

    #[test]
    fn name_from_url_strips_dot_git_suffix() {
        assert_eq!(name_from_url("https://github.com/org/myrepo.git"), "myrepo");
    }

    #[test]
    fn name_from_url_handles_trailing_slash() {
        assert_eq!(name_from_url("https://github.com/org/repo/"), "repo");
    }

    // ── strip_root ───────────────────────────────────────────────────────────

    /// Kills `replace strip_root -> Option<String> with None`,
    /// `with Some(String::new())`, and `with Some("xyzzy".into())`.
    #[test]
    fn strip_root_strips_matching_prefix() {
        let result = strip_root("/workspace/src/foo.ts", Path::new("/workspace"));
        assert_eq!(result, Some("src/foo.ts".to_string()));
    }

    #[test]
    fn strip_root_returns_none_for_non_matching_prefix() {
        let result = strip_root("/other/src/foo.ts", Path::new("/workspace"));
        assert!(result.is_none());
    }

    #[test]
    fn strip_root_exact_match_returns_empty_string() {
        let result = strip_root("/workspace", Path::new("/workspace"));
        assert_eq!(result, Some(String::new()));
    }

    // ── compare_edges ────────────────────────────────────────────────────────

    /// Kills `replace compare_edges -> Result<(), String> with Ok(())` and
    /// the `delete !` mutant that skips counting missing edges.
    /// Also kills the `missing_count += 1` → `*= 1` and `-= 1` mutants.
    #[test]
    fn compare_edges_returns_ok_when_filescope_matches_oracle() {
        let mut filescope: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        filescope
            .entry("a.ts".into())
            .or_default()
            .insert("b.ts".into());

        let mut oracle: BTreeMap<String, Vec<String>> = BTreeMap::new();
        oracle.insert("a.ts".into(), vec!["b.ts".into()]);

        assert!(compare_edges(&filescope, &oracle).is_ok());
    }

    /// Kills `replace > with ==`, `replace > with <`, `replace > with >=`
    /// on the `missing_count > 0` guard, the `delete !` on contains check,
    /// and the `+=` → `*=` / `-=` mutations on missing_count.
    #[test]
    fn compare_edges_returns_err_when_oracle_has_edge_missing_in_filescope() {
        let filescope: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

        let mut oracle: BTreeMap<String, Vec<String>> = BTreeMap::new();
        oracle.insert("a.ts".into(), vec!["b.ts".into()]);

        let result = compare_edges(&filescope, &oracle);
        assert!(result.is_err(), "expected Err when oracle edge is missing");
    }

    #[test]
    fn compare_edges_returns_ok_when_filescope_has_extra_edges_not_in_oracle() {
        let mut filescope: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        filescope
            .entry("a.ts".into())
            .or_default()
            .insert("b.ts".into());
        filescope
            .entry("a.ts".into())
            .or_default()
            .insert("c.ts".into()); // extra

        let mut oracle: BTreeMap<String, Vec<String>> = BTreeMap::new();
        oracle.insert("a.ts".into(), vec!["b.ts".into()]);

        assert!(compare_edges(&filescope, &oracle).is_ok());
    }

    // ── compare_affected ─────────────────────────────────────────────────────

    /// Kills `replace compare_affected -> Result<(), String> with Ok(())`.
    #[test]
    fn compare_affected_returns_ok_when_filescope_matches_oracle() {
        let filescope: BTreeSet<String> = ["a.ts".into(), "b.ts".into()].into();
        let oracle = vec!["a.ts".into(), "b.ts".into()];
        assert!(compare_affected(&filescope, &oracle).is_ok());
    }

    /// Kills `delete !` on the `if !missing.is_empty()` return guard (line 289)
    /// and `replace compare_affected -> Result<(), String> with Ok(())`.
    #[test]
    fn compare_affected_returns_err_when_oracle_has_file_missing_in_filescope() {
        let filescope: BTreeSet<String> = BTreeSet::new();
        let oracle = vec!["missing.ts".into()];
        let result = compare_affected(&filescope, &oracle);
        assert!(result.is_err(), "expected Err when oracle file is missing");
    }

    #[test]
    fn compare_affected_returns_ok_when_filescope_has_extra_files_not_in_oracle() {
        let filescope: BTreeSet<String> = ["a.ts".into(), "extra.ts".into()].into();
        let oracle = vec!["a.ts".into()];
        assert!(compare_affected(&filescope, &oracle).is_ok());
    }
}
