//! FileScope CLI — static import graph analyzer for TypeScript/Rust projects.
//!
//! The `filescope` binary exposes the `affected` sub-command for computing which
//! source files are affected by a set of changes. The lockfile flags extend this
//! to include changes detected by comparing two lockfile snapshots.
//!
//! # Usage
//!
//! ```text
//! # Source-file-only affected set:
//! filescope affected --changed a.ts b.ts
//!
//! # Include lockfile changes (explicit old/new):
//! filescope affected --changed a.ts --lockfile-old old.lock --lockfile-new new.lock
//!
//! # Include lockfile changes (diff against git HEAD):
//! filescope affected --changed a.ts --lockfile-diff pnpm-lock.yaml
//! ```

use std::collections::HashSet;
use std::path::PathBuf;
use std::process;

use clap::{Args, Parser, Subcommand};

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
    /// Source files that changed (git-root-relative paths).
    #[arg(long, num_args = 0..)]
    changed: Vec<PathBuf>,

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
/// Computes changed packages from lockfile flags (if any), then would feed
/// them into the affected-set BFS. In this initial implementation we print
/// the changed packages as JSON to stdout — full graph integration requires
/// a running graph build which is out of scope for this CLI task.
fn run_affected(args: AffectedArgs) -> Result<(), String> {
    let changed_packages = resolve_changed_packages(&args)?;

    // Output changed packages as JSON lines (consumed by tooling).
    let output = serde_json::json!({
        "changed_files": args.changed.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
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
