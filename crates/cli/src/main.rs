//! FileScope CLI — static import graph analyzer for TypeScript/Rust projects.
//!
//! The `filescope` binary exposes the `affected` sub-command for computing which
//! source files are affected by a set of changes. Source files and changed files
//! are discovered automatically via git by default; explicit overrides are
//! available via `--files` and `--changed`.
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
//! ```

use std::collections::HashSet;
use std::path::PathBuf;
use std::process;

use clap::{Args, Parser, Subcommand};

use filescope_discovery::{DiscoveryOptions, ExplicitSources, GitSourceDiscovery, SourceDiscovery};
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
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Command::Affected(args) => {
            if let Err(e) = run_affected(args) {
                eprintln!("error: {e}");
                process::exit(1);
            }
        }
    }
}

/// Runs the `affected` sub-command.
///
/// Discovers source files and changed files via git by default. When `--files`
/// is provided, uses those files instead of automatic discovery. When `--changed`
/// is provided, uses those as the changed set instead of computing from `--base`.
fn run_affected(args: AffectedArgs) -> Result<(), String> {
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

    // If --changed was provided, override the discovered changed files.
    let changed_files: Vec<String> = if !args.changed.is_empty() {
        args.changed
            .iter()
            .map(|p| p.display().to_string())
            .collect()
    } else {
        snapshot
            .changed_files
            .unwrap_or_default()
            .iter()
            .map(|p| p.display().to_string())
            .collect()
    };

    let output = serde_json::json!({
        "discovered_files": snapshot.all_files.len(),
        "changed_files": changed_files,
        "changed_packages": changed_packages.iter().cloned().collect::<Vec<_>>(),
    });
    println!("{output}");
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
