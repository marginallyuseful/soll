//! FileScope CLI — static import graph analyzer for TypeScript/Rust projects.
//!
//! The `filescope` binary exposes sub-commands for computing affected files and
//! inspecting individual file edges. Source files and changed files are discovered
//! automatically via git by default; explicit overrides are available via `--files`
//! and `--changed`.
//!
//! # Usage
//!
//! ```text
//! # Zero-config: discover files and changes automatically
//! filescope affected --base main
//!
//! # Override: explicit changed files
//! filescope affected --changed a.ts b.ts
//!
//! # Override: explicit source file list
//! filescope affected --files src/a.ts src/b.ts --base main
//!
//! # Include lockfile changes (diff against git HEAD):
//! filescope affected --changed a.ts --lockfile-diff pnpm-lock.yaml
//!
//! # Fail with exit code 1 if any soft errors are present:
//! filescope affected --changed a.ts --strict
//!
//! # Inspect a single file's edges:
//! filescope inspect src/components/Button.tsx
//! ```

use std::collections::HashSet;
use std::path::PathBuf;
use std::process;
use std::time::Instant;

use clap::{Args, Parser, Subcommand};

use filescope_cli::affected::{AffectedData, AffectedFiles};
use filescope_cli::explain::explain_affected;
use filescope_cli::inspect::inspect_file;
use filescope_cli::output::{CliError, CliResponse, Timing};
use filescope_core::vfs::OsFs;
use filescope_core::WorkspaceTopology;
use filescope_discovery::{DiscoveryOptions, ExplicitSources, GitSourceDiscovery, SourceDiscovery};
use filescope_graph::affected::AffectedSet;
use filescope_graph::facts_pipeline::FactsPipelineBuilder;
use filescope_lockfile::composite::compute_composite_hashes;
use filescope_lockfile::diff::diff_lockfiles;
use filescope_lockfile::parser::parser_for_path;

/// FileScope — static import graph analyzer.
///
/// Scopes developer workflows (tests, lint, builds) to only the files affected
/// by a change, including changes detected via lockfile diffs.
#[derive(Parser, Debug)]
#[command(name = "filescope", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// Available sub-commands.
#[derive(Subcommand, Debug)]
enum Command {
    /// Compute the set of source files affected by a change.
    Affected(AffectedArgs),
    /// Inspect a single file: show its forward (imports) and reverse (importedBy) edges.
    Inspect(InspectArgs),
}

/// Arguments for the `affected` sub-command.
#[derive(Args, Debug)]
struct AffectedArgs {
    /// Explicit source file list (overrides automatic git discovery).
    ///
    /// When provided, only these files are included in the graph.
    /// When omitted, files are discovered automatically via git.
    #[arg(long, num_args = 0..)]
    files: Vec<PathBuf>,

    /// Source files that changed (overrides automatic change detection).
    ///
    /// When provided, these are used as the changed-file set instead of
    /// computing changes from `--base`.
    #[arg(long, num_args = 0..)]
    changed: Vec<PathBuf>,

    /// Base ref for automatic change detection (e.g., "main", "HEAD~1").
    ///
    /// When provided without `--changed`, the discovery layer computes
    /// changed files via `git diff` against this ref.
    #[arg(long)]
    base: Option<String>,

    /// Path to the old lockfile for comparison.
    ///
    /// Must be used together with `--lockfile-new`. The two lockfiles are
    /// parsed, composite-hashed, and diffed to produce a set of changed packages.
    #[arg(long, requires = "lockfile_new")]
    lockfile_old: Option<PathBuf>,

    /// Path to the new lockfile for comparison.
    ///
    /// Must be used together with `--lockfile-old`.
    #[arg(long, requires = "lockfile_old")]
    lockfile_new: Option<PathBuf>,

    /// Path to a lockfile to diff against its git HEAD version.
    ///
    /// Reads the current file from disk and the old version from
    /// `git show HEAD:<path>`, then diffs them. Conflicts with
    /// `--lockfile-old` / `--lockfile-new`.
    #[arg(long, conflicts_with_all = ["lockfile_old", "lockfile_new"])]
    lockfile_diff: Option<PathBuf>,

    /// Treat soft errors (unresolved imports, etc.) as hard failures.
    ///
    /// When set, the command exits with code 1 if the `errors` array in
    /// the JSON envelope is non-empty, even if the graph was built successfully.
    #[arg(long)]
    strict: bool,

    /// Annotate each affected file with the reason it was included.
    ///
    /// When set, the `files` array in the output switches from plain strings
    /// to objects with `path`, `reason`, and `via` fields.
    #[arg(long)]
    explain: bool,

    /// Truncate the `via` import chain to the last N hops (closest to the file).
    ///
    /// Requires `--explain`. When `N` is 0, `via` is empty for all entries.
    #[arg(long, requires = "explain")]
    explain_depth: Option<usize>,
}

/// Arguments for the `inspect` sub-command.
#[derive(Args, Debug)]
struct InspectArgs {
    /// Git-root-relative path to the file to inspect.
    file: PathBuf,

    /// Exit 1 if the errors array is non-empty.
    ///
    /// Without `--strict`, the command exits 0 even when errors are present
    /// (e.g. unresolved imports). With `--strict`, any non-empty errors array
    /// causes exit 1.
    #[arg(long)]
    strict: bool,
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Command::Affected(args) => {
            let strict = args.strict;
            match run_affected(args) {
                Ok(exit_code) => process::exit(exit_code),
                Err(e) => {
                    let response: CliResponse<AffectedData> = CliResponse::err(vec![CliError {
                        code: "HARD_FAILURE".to_string(),
                        message: e,
                        file: None,
                        line: None,
                        column: None,
                        help: None,
                    }]);
                    response.print();
                    if strict {
                        process::exit(1);
                    }
                    process::exit(1);
                }
            }
        }
        Command::Inspect(args) => {
            if let Err(exit_code) = run_inspect(args) {
                process::exit(exit_code);
            }
        }
    }
}

/// Runs the `affected` sub-command and returns an exit code.
///
/// Returns `Ok(0)` on success (even when the affected set is empty).
/// Returns `Ok(1)` when `--strict` is set and soft errors are present.
/// Returns `Err(msg)` on a hard failure that prevented graph construction.
fn run_affected(args: AffectedArgs) -> Result<i32, String> {
    let start = Instant::now();
    let cwd = std::env::current_dir().map_err(|e| format!("cannot determine cwd: {e}"))?;
    let changed_packages = resolve_changed_packages(&args)?;

    // Discover or use explicit source files.
    let discovery_options = DiscoveryOptions {
        base_ref: args.base.clone(),
        ..Default::default()
    };

    let snapshot = if args.files.is_empty() {
        GitSourceDiscovery::new()
            .discover(&cwd, &discovery_options)
            .map_err(|e| format!("discovery failed: {e}"))?
    } else {
        let explicit = if args.changed.is_empty() {
            ExplicitSources::new(args.files.clone())
        } else {
            ExplicitSources::new(args.files.clone()).with_changed(args.changed.clone())
        };
        explicit
            .discover(&cwd, &discovery_options)
            .map_err(|e| format!("discovery failed: {e}"))?
    };

    // Determine the changed files (seed set for affected-set BFS).
    let changed_file_paths: Vec<PathBuf> = if !args.changed.is_empty() {
        args.changed.clone()
    } else {
        snapshot.changed_files.clone().unwrap_or_default()
    };

    // Build the import graph from all discovered source files.
    let vfs = OsFs;
    let topology = WorkspaceTopology::empty();
    let build_result =
        FactsPipelineBuilder::new().build(&snapshot.all_files, &cwd, &topology, &vfs);

    let graph = &build_result.graph;
    let interner = &build_result.interner;

    // Collect soft errors from the graph build diagnostics.
    let mut errors: Vec<CliError> = build_result
        .diagnostics
        .diagnostics()
        .iter()
        .map(|d| CliError {
            code: "DIAGNOSTIC".to_string(),
            message: d.message.clone(),
            file: d.file.clone(),
            line: None,
            column: None,
            help: None,
        })
        .collect();

    // Resolve changed file paths to FileIds via the interner.
    let mut changed_ids: Vec<filescope_core::FileId> = Vec::new();
    for path in &changed_file_paths {
        let abs = if path.is_absolute() {
            path.clone()
        } else {
            cwd.join(path)
        };
        let path_str = abs.to_string_lossy();
        match interner.lookup(&path_str) {
            Some(id) => changed_ids.push(filescope_core::FileId::new(id)),
            None => {
                errors.push(CliError {
                    code: "CHANGED_FILE_NOT_IN_GRAPH".to_string(),
                    message: format!("changed file not in graph: {}", path.display()),
                    file: Some(path.display().to_string()),
                    line: None,
                    column: None,
                    help: None,
                });
            }
        }
    }

    // Compute the affected set from changed files and changed packages.
    let affected = AffectedSet::compute_with_deps(&changed_ids, &changed_packages, graph);

    // Build the files list — annotated when --explain is set, plain otherwise.
    let files = if args.explain {
        let entries = explain_affected(
            &changed_ids,
            &changed_packages,
            graph,
            interner,
            &cwd,
            args.explain_depth,
        );
        AffectedFiles::Explained(entries)
    } else {
        let mut paths: Vec<String> = affected
            .all_files()
            .iter()
            .filter_map(|&fid| graph.node(fid))
            .map(|node| node.path.to_string_lossy().into_owned())
            .collect();
        paths.sort();
        AffectedFiles::Simple(paths)
    };

    let mut test_files: Vec<String> = affected
        .test_files()
        .iter()
        .filter_map(|&fid| graph.node(fid))
        .map(|node| node.path.to_string_lossy().into_owned())
        .collect();
    test_files.sort();

    let changed_file_strings: Vec<String> = changed_file_paths
        .iter()
        .map(|p| p.display().to_string())
        .collect();

    let changed_package_strings: Vec<String> = changed_packages.iter().cloned().collect();

    let data = AffectedData {
        files,
        test_files,
        changed_files: changed_file_strings,
        changed_packages: changed_package_strings,
        node_count: graph.node_count(),
        edge_count: graph.edge_count(),
    };

    let elapsed_ms = start.elapsed().as_millis() as u64;
    let has_errors = !errors.is_empty();

    let response = CliResponse::ok(
        data,
        errors,
        Timing {
            total_ms: elapsed_ms,
            parse_ms: 0,
            resolve_ms: 0,
            graph_ms: 0,
        },
    );
    response.print();

    if args.strict && has_errors {
        Ok(1)
    } else {
        Ok(0)
    }
}

/// Runs the `inspect` sub-command.
///
/// Builds the full import graph via git auto-discovery, looks up the target
/// file, and prints the JSON envelope containing forward and reverse edges.
/// Returns `Err(1)` on `FILE_NOT_FOUND` or when `--strict` is set and errors
/// are non-empty.
fn run_inspect(args: InspectArgs) -> Result<(), i32> {
    let cwd = std::env::current_dir().map_err(|e| {
        eprintln!("error: cannot determine cwd: {e}");
        1i32
    })?;

    // Auto-discover all source files via git.
    let options = DiscoveryOptions::default();
    let snapshot = GitSourceDiscovery::new()
        .discover(&cwd, &options)
        .map_err(|e| {
            eprintln!("error: discovery failed: {e}");
            1i32
        })?;

    let topology = WorkspaceTopology::empty();
    let result = FactsPipelineBuilder::new().build(&snapshot.all_files, &cwd, &topology, &OsFs);

    let file_str = args.file.to_string_lossy();
    let outcome = inspect_file(&file_str, &cwd, &result);

    let json = serde_json::to_string(&outcome).unwrap_or_else(|e| {
        format!(r#"{{"ok":false,"errors":[{{"code":"SERIALIZE_ERROR","message":"{e}"}}]}}"#)
    });
    println!("{json}");

    if !outcome.ok {
        return Err(1);
    }
    if args.strict && !outcome.errors.is_empty() {
        return Err(1);
    }
    Ok(())
}

/// Resolves the set of changed external packages from lockfile arguments.
///
/// Returns an empty set if no lockfile flags are specified (source-file-only mode).
fn resolve_changed_packages(args: &AffectedArgs) -> Result<HashSet<String>, String> {
    if let (Some(old_path), Some(new_path)) = (&args.lockfile_old, &args.lockfile_new) {
        // Explicit old/new lockfile pair.
        let old_content = std::fs::read_to_string(old_path)
            .map_err(|e| format!("failed to read {}: {e}", old_path.display()))?;
        let new_content = std::fs::read_to_string(new_path)
            .map_err(|e| format!("failed to read {}: {e}", new_path.display()))?;

        let old_hashes = parse_and_hash(old_path, &old_content)?;
        let new_hashes = parse_and_hash(new_path, &new_content)?;
        return Ok(diff_lockfiles(&old_hashes, &new_hashes));
    }

    if let Some(diff_path) = &args.lockfile_diff {
        // Diff current file against git HEAD.
        let new_content = std::fs::read_to_string(diff_path)
            .map_err(|e| format!("failed to read {}: {e}", diff_path.display()))?;
        let old_content = git_show_head(diff_path)?;

        let old_hashes = parse_and_hash(diff_path, &old_content)?;
        let new_hashes = parse_and_hash(diff_path, &new_content)?;
        return Ok(diff_lockfiles(&old_hashes, &new_hashes));
    }

    Ok(HashSet::new())
}

/// Parses a lockfile at `path` from `content` and returns composite hashes.
fn parse_and_hash(
    path: &std::path::Path,
    content: &str,
) -> Result<
    std::collections::HashMap<String, filescope_lockfile::types::PackageCompositeHash>,
    String,
> {
    let parser =
        parser_for_path(path).ok_or_else(|| format!("unsupported lockfile: {}", path.display()))?;
    let lockfile = parser
        .parse(content)
        .map_err(|e| format!("parse error: {e}"))?;
    Ok(compute_composite_hashes(&lockfile))
}

/// Reads the HEAD version of a file using `git show HEAD:<path>`.
///
/// Returns an error string if git is unavailable or the path has no HEAD version.
fn git_show_head(path: &std::path::Path) -> Result<String, String> {
    let path_str = path
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 path: {}", path.display()))?;

    let output = process::Command::new("git")
        .args(["show", &format!("HEAD:{path_str}")])
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git show HEAD:{path_str} failed: {stderr}"));
    }

    String::from_utf8(output.stdout).map_err(|e| format!("git output is not UTF-8: {e}"))
}
