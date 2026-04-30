//! The `soll strip` subcommand.
//!
//! Resolves the before-source from `--before` or `git show <base>:<path>`,
//! reads the after-source from disk, calls `soll-strip`, and prints either
//! raw bytes (`--format=raw`, default) or a JSON envelope (`--format=json`).

use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use clap::{Args, Subcommand};

use crate::output::{CliError, StripCliResponse, StripData, StripTiming};
use soll_strip::{strip, Language, StripError, StripOptions};

/// Args for the `strip` subcommand.
#[derive(Args, Debug)]
pub struct StripArgs {
    /// Path to the after-source file (working-tree mode). Also used to look up
    /// the before-source via `git show <base>:<path>` unless `--before` is set.
    pub path: PathBuf,

    /// Git ref whose version of `path` is used as the before-source. Default: HEAD.
    #[arg(long)]
    pub base: Option<String>,

    /// Explicit before-source file path. Overrides `--base`.
    #[arg(long)]
    pub before: Option<PathBuf>,

    /// Strip comment-only changes (level-3 stripping). Default: off.
    #[arg(long)]
    pub strip_comments: bool,

    /// Output destination. Default: stdout.
    #[arg(long)]
    pub output: Option<PathBuf>,

    /// Output format: `raw` (default — file bytes) or `json` (envelope).
    #[arg(long, default_value = "raw")]
    pub format: String,
}

/// Test-only re-export so the parsing tests in `tests/strip_cmd_tests.rs` can
/// exercise `StripArgs` through clap.
#[derive(Subcommand, Debug)]
pub enum TestableCommand {
    Strip(StripArgs),
}

/// Runs the `strip` subcommand. Returns the process exit code.
pub fn run(args: StripArgs) -> i32 {
    let started = Instant::now();

    // Resolve before bytes. When git show fails (e.g. the file is new and
    // has no version at `<base>`), fall back to empty bytes per the spec's
    // "new file ⇒ emit after verbatim" rule. Hard errors only surface when
    // the user explicitly passed `--before` for an unreadable path.
    let before = match resolve_before(&args) {
        Ok(b) => b,
        Err(BeforeResolveError::ExplicitMissing(msg)) => {
            return print_error(&args, msg, "STRIP_BEFORE_RESOLVE_FAILED");
        }
        Err(BeforeResolveError::GitMiss) => Vec::new(),
    };

    // Read after bytes.
    let after = match std::fs::read(&args.path) {
        Ok(b) => b,
        Err(e) => {
            return print_error(
                &args,
                format!("failed to read {}: {}", args.path.display(), e),
                "STRIP_READ_FAILED",
            );
        }
    };

    let language = match detect_language(&args.path) {
        Some(l) => l,
        None => {
            return print_error(
                &args,
                format!(
                    "unsupported file extension for {}: only .ts/.tsx/.d.ts are supported in v1",
                    args.path.display()
                ),
                "STRIP_UNSUPPORTED_LANGUAGE",
            );
        }
    };

    let opts = StripOptions {
        language,
        strip_comments: args.strip_comments,
    };

    let strip_start = Instant::now();
    let stage_result = strip(&before, &after, &opts);
    let strip_elapsed_ms = strip_start.elapsed().as_millis() as u64;

    // Approximate breakdown — soll-strip does not yet expose stage timings.
    // Each stage gets a third of total wall-clock time as a placeholder;
    // replace with real per-stage measurements when soll-strip exposes them.
    let parse_ms = strip_elapsed_ms / 3;
    let diff_ms = strip_elapsed_ms / 3;
    let emit_ms = strip_elapsed_ms.saturating_sub(parse_ms + diff_ms);

    let output = match stage_result {
        Ok(o) => o,
        Err(e) => return print_strip_error(&args, e),
    };

    let total_ms = started.elapsed().as_millis() as u64;

    write_output(
        &args,
        &output.bytes,
        output.essential_byte_count,
        output.total_byte_count,
        total_ms,
        parse_ms,
        diff_ms,
        emit_ms,
    )
}

/// Distinguishes "user gave a bad explicit path" (hard error) from "git has
/// no version of the file at `<base>`" (treated as new file → empty before).
enum BeforeResolveError {
    /// User passed `--before <path>` but the file could not be read.
    ExplicitMissing(String),
    /// `git show <base>:<path>` returned non-zero. The file is treated as new.
    GitMiss,
}

fn resolve_before(args: &StripArgs) -> Result<Vec<u8>, BeforeResolveError> {
    if let Some(p) = &args.before {
        return std::fs::read(p).map_err(|e| {
            BeforeResolveError::ExplicitMissing(format!("failed to read {}: {}", p.display(), e))
        });
    }
    let base = args.base.as_deref().unwrap_or("HEAD");
    git_show(base, &args.path).map_err(|_| BeforeResolveError::GitMiss)
}

fn git_show(base: &str, path: &std::path::Path) -> Result<Vec<u8>, String> {
    // Run git from the after-file's directory and pass the basename. This
    // makes `git show <ref>:<rel>` resolve correctly regardless of the CLI's
    // own cwd and regardless of whether `path` is absolute or relative,
    // provided the file lives at the repo root next to its parent dir.
    // For files in subdirectories, `git -C <dir> ls-files --full-name`
    // gives the repo-root-relative path that `git show` requires.
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let basename = path
        .file_name()
        .ok_or_else(|| format!("path has no file name: {}", path.display()))?
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 path: {}", path.display()))?;

    let ls_out = Command::new("git")
        .args(["ls-files", "--full-name", "--", basename])
        .current_dir(&dir)
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !ls_out.status.success() {
        let stderr = String::from_utf8_lossy(&ls_out.stderr);
        return Err(format!(
            "git ls-files --full-name {basename} failed in {}: {stderr}",
            dir.display()
        ));
    }
    let rel_str = std::str::from_utf8(&ls_out.stdout)
        .map_err(|e| format!("git ls-files output not UTF-8: {e}"))?
        .lines()
        .next()
        .ok_or_else(|| format!("{} is not tracked by git", path.display()))?
        .to_string();

    let output = Command::new("git")
        .args(["show", &format!("{base}:{rel_str}")])
        .current_dir(&dir)
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git show {base}:{rel_str} failed: {stderr}"));
    }
    Ok(output.stdout)
}

fn detect_language(path: &std::path::Path) -> Option<Language> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("ts") | Some("d.ts") | Some("mts") | Some("cts") => Some(Language::Typescript),
        Some("tsx") => Some(Language::Tsx),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn write_output(
    args: &StripArgs,
    bytes: &[u8],
    essential_bytes: u64,
    total_bytes: u64,
    total_ms: u64,
    parse_ms: u64,
    diff_ms: u64,
    emit_ms: u64,
) -> i32 {
    if args.format == "json" {
        let resp = StripCliResponse::ok(
            StripData {
                path: args.path.to_string_lossy().into_owned(),
                stripped: String::from_utf8_lossy(bytes).into_owned(),
                essential_bytes,
                total_bytes,
            },
            StripTiming {
                total_ms,
                parse_ms,
                diff_ms,
                emit_ms,
            },
        );
        resp.print();
        return 0;
    }
    if let Some(out_path) = &args.output {
        if let Err(e) = std::fs::write(out_path, bytes) {
            eprintln!("failed to write {}: {}", out_path.display(), e);
            return 1;
        }
        return 0;
    }
    use std::io::Write;
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    if handle.write_all(bytes).is_err() {
        return 1;
    }
    0
}

fn print_strip_error(args: &StripArgs, err: StripError) -> i32 {
    let (code, msg) = match err {
        StripError::ParseFailed { side, byte_offset } => (
            "STRIP_PARSE_FAILED",
            format!("tree-sitter parse failed on {side:?} side at byte {byte_offset}"),
        ),
        StripError::InvalidEncoding { side } => (
            "STRIP_INVALID_ENCODING",
            format!("{side:?} input is not valid UTF-8"),
        ),
    };
    print_error(args, msg, code)
}

fn print_error(args: &StripArgs, msg: String, code: &str) -> i32 {
    if args.format == "json" {
        let resp = StripCliResponse::err(vec![CliError {
            code: code.into(),
            message: msg,
            file: Some(args.path.to_string_lossy().into_owned()),
            line: None,
            column: None,
            help: None,
        }]);
        resp.print();
    } else {
        eprintln!("{code}: {msg}");
    }
    1
}
