//! Soll CLI — static import graph analyzer for TypeScript/Rust projects.
//!
//! The `soll` binary exposes sub-commands for computing affected files and
//! inspecting individual file edges. Source files and changed files are discovered
//! automatically via git by default; explicit overrides are available via `--files`
//! and `--changed`.
//!
//! # Usage
//!
//! ```text
//! # Zero-config: discover files and changes automatically
//! soll affected --base main
//!
//! # Override: explicit changed files
//! soll affected --changed a.ts b.ts
//!
//! # Override: explicit source file list
//! soll affected --files src/a.ts src/b.ts --base main
//!
//! # Lockfile / manifest changes (pnpm-lock.yaml, package.json, ...) among
//! # --changed paths are auto-detected — no flag needed. See
//! # `soll_core::config::AffectedConfig` (soll.toml `[affected]
//! # manifest-deopt`) to disable this behavior:
//! soll affected --changed a.ts pnpm-lock.yaml
//!
//! # Fail with exit code 1 if any soft errors are present:
//! soll affected --changed a.ts --strict
//!
//! # Inspect a single file's edges:
//! soll inspect src/components/Button.tsx
//! ```

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;
use std::time::Instant;

use clap::{Args, Parser, Subcommand};

use soll_cli::affected::{AffectedData, AffectedFileEntry, DeoptInfo};
use soll_cli::diagnose::{
    generate_toml_recommendation, measure_plugin_contributions, DiagnoseResult,
};
use soll_cli::explain::{explain_affected, resolve_path};
use soll_cli::generated_setup::{merge_into_existing, setup_notes, GeneratedSetup};
use soll_cli::graph_builder::{
    build_graph, build_graph_with_mode, build_graph_with_overlay, DiagnoseInputs,
    GraphBuildOptions, GraphTiming, RestoreRequest,
};
use soll_cli::output::{
    AnalysisData, CliError, CliResponse, ConfigData, FactsCacheTiming, FileTimingEntry,
    ParseProfile, PhaseTiming, ReducerGroupTiming, ReducerTiming, ResolveData, Timing,
};
use soll_cli::python_taint::add_files_that_reach_taint;
use soll_cli::trace_audit::{
    audit as audit_trace, check_trace, render_text, run_traced, static_closure, AuditReport,
    TraceSession,
};
use soll_cli::trace_batch::{
    read_trace_in_order, split_by_test, test_runs, write_test_list, AuditBatchData, TestRun,
};
use soll_cli::trace_skip::{
    forget_tests, record_run, select_tests, SelectionMode, TestSelection, TracedAffectedData,
};
use soll_cli_inspect::output::{
    DisplayFilter, InspectData, InspectOptions, OutputFormat, StructuralFilter,
};
use soll_core::config::{ConfigWarning, SollConfig, KNOWN_COLLECTORS};
use soll_core::error::Diagnostic;
use soll_core::vfs::{OsFs, Vfs};
use soll_facts::custom::dynamic_require::DynamicRequireCollector;
use soll_facts::custom::jest_mock::JestMockCollector;
use soll_facts::custom::react_lazy::ReactLazyCollector;
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_graph::affected::{AffectedSet, SelectionTask};
use soll_graph::directory_dependents::DirectoryDependents;
use soll_graph::dirty_overlay::{OverlayFallback, OverlayPolicy};
use soll_plugin::builtins::pytest::{
    is_python_report, is_selection_neutral, mark_changed_entry_point_manifests,
};
use soll_plugin::registry::PluginRegistry;
use soll_store::git_cache::GitCache;

use soll_facts::types::FactsMap;

use soll_lockfile::composite::compute_composite_hashes;

use soll_plugin::builtins::generated::collector::{GeneratedHeaderAnnotation, GENERATED_HEADER};
use soll_plugin::builtins::generated::comment_syntax::CommentSyntax;
use soll_plugin::builtins::generated::config::GeneratedConfig;
use soll_plugin::builtins::generated::header::replace_or_prepend_header;
use soll_plugin::builtins::generated::input_hash::compute_input_hash;
use soll_plugin::builtins::generated::GeneratedPlugin;

/// Soll — static import graph analyzer.
///
/// Scopes developer workflows (tests, lint, builds) to only the files affected
/// by a change, including changes detected via lockfile diffs.
#[derive(Parser, Debug)]
#[command(name = "soll", version)]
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
    /// Check a plugin's status across all files in the graph.
    Check(CheckArgs),
    /// Show the active configuration after merging soll.toml with CLI overrides.
    Config(ConfigArgs),
    /// Auto-detect required provisions and recommend a soll.toml.
    Diagnose(DiagnoseArgs),
    /// Run one test file under a file-access tracer and compare the traced reads with the static closure.
    Audit(AuditArgs),
}

/// Arguments for the `audit` sub-command.
///
/// Runs the command after `--` with a Node preload that records module loads
/// and file reads. The command runs the test files named by `--test`. The
/// report lists each traced read outside the static closure of a test and
/// each closure file that the run did not read. With more than one `--test`,
/// one run gives one report for each test file. The report has `incomplete`
/// set when the command does not exit with 0. The exit code is 0 when the
/// audit ran, also with misses, and non-zero when the command cannot start.
/// The static closure is the closure that test selection uses.
#[derive(Args, Debug)]
struct AuditArgs {
    /// A test file that the command runs, relative to the current directory. Repeat the option for a batched run.
    #[arg(long, required = true)]
    test: Vec<PathBuf>,

    /// Print the report as a JSON envelope.
    #[arg(long)]
    json: bool,

    /// Store the traced inputs of each test with a content hash when the command exits 0.
    ///
    /// A command that fails removes the stored trace of each test. `affected --trace`
    /// reads the store.
    #[arg(long)]
    record: bool,

    /// The command and its arguments.
    #[arg(last = true, required = true, num_args = 1..)]
    command: Vec<String>,
}

/// Arguments for the `diagnose` sub-command.
#[derive(Args, Debug)]
struct DiagnoseArgs {
    /// Write the recommended config to soll.toml instead of printing to stdout.
    #[arg(long)]
    write: bool,
}

/// Arguments for the `check` sub-command.
///
/// Runs a named plugin's affected projection against the full graph (all nodes
/// are treated as affected) and outputs the result as a JSON envelope. With
/// `--strict`, exits non-zero when any generated file is stale.
#[derive(Args, Debug)]
struct CheckArgs {
    /// Plugin to check (e.g., "generated").
    #[arg(value_name = "PLUGIN")]
    plugin: String,

    /// Exit with non-zero code if any check fails.
    #[arg(long)]
    strict: bool,

    /// Disable each on-disk cache: the facts cache, the manifest with its
    /// graph and resolution caches, and the OID snapshot.
    ///
    /// The run parses each file fresh and writes no cache.
    #[arg(long)]
    no_cache: bool,
}

/// Arguments for the `config` sub-command.
///
/// Without a plugin argument, displays the active configuration as JSON.
/// With a plugin name (e.g., `soll config generated`), operates on
/// plugin-specific config. The `--write` flag enables mutation (stamping
/// headers for the generated plugin). The `--file` flag restricts stamping
/// to a single dist file.
#[derive(Args, Debug)]
struct ConfigArgs {
    /// Plugin name for plugin-specific config operations (e.g., "generated").
    #[arg(value_name = "PLUGIN")]
    plugin: Option<String>,

    /// Write changes (stamp headers for generated plugin).
    #[arg(long)]
    write: bool,

    /// Specific file to stamp (requires --write and a plugin).
    #[arg(long, requires = "write")]
    file: Option<PathBuf>,

    /// Source entrypoints for stamping (repeatable, requires --write).
    ///
    /// Specifies the `@soll-source` lines to embed in the header. When omitted,
    /// entrypoints are read from the existing header (if any). This flag is
    /// required when stamping a file for the first time (no existing header).
    #[arg(long = "source", requires = "write")]
    sources: Vec<String>,

    /// Enable a provision by name (repeatable).
    #[arg(long = "provision")]
    provisions: Vec<String>,

    /// Enable a fact collector by name (repeatable).
    #[arg(long = "collector")]
    collector: Vec<String>,

    /// Disable all provisions and collectors (pure core pipeline).
    #[arg(long)]
    core_only: bool,

    /// Disable each on-disk cache: the facts cache, the manifest with its
    /// graph and resolution caches, and the OID snapshot.
    ///
    /// The run parses each file fresh and writes no cache.
    #[arg(long)]
    no_cache: bool,
}

/// Arguments for the `affected` sub-command.
#[derive(Args, Debug)]
struct AffectedArgs {
    /// Plugin projection name (e.g., "gha" or "pytest").
    ///
    /// When provided, runs the plugin's affected projection instead of
    /// the standard file-level affected output.
    #[arg(value_name = "PLUGIN")]
    plugin: Option<String>,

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

    /// Include untracked files that git does not ignore.
    ///
    /// Without this flag, discovery reads only git-tracked files when `--base`
    /// or `--changed` is given, or when a CI environment is detected. That
    /// skips the ~1s untracked-file walk. Use this flag to force full file
    /// discovery in each of these cases.
    #[arg(long)]
    include_untracked: bool,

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

    /// Enable additional provisions for this run.
    ///
    /// Accepts provision names like `bundler` or `browser-test`.
    /// Can be specified multiple times. Enables the named provision
    /// on top of the loaded soll.toml config, in addition to any
    /// `--provision` flags.
    #[arg(long = "enable")]
    enable: Vec<String>,

    /// Comma-separated list of fact collectors to activate.
    ///
    /// Available values: `test-case`, `jest-mock`, `dynamic-require`,
    /// `react-lazy`, `all`, `none`.
    ///
    /// - `all` — activates all four built-in collectors.
    /// - `none` — explicitly disables all collectors (same as omitting the flag).
    /// - Omitting the flag — no collectors run (core import/export only).
    ///
    /// Example: `--collectors test-case,jest-mock`
    #[arg(long)]
    collectors: Option<String>,

    /// Disable each on-disk cache: the facts cache, the manifest with its
    /// graph and resolution caches, the OID snapshot and the git pack reader.
    ///
    /// The run reads each file from the working tree, parses it fresh and
    /// writes no cache. Use this flag when the result must not depend on an
    /// earlier run. Each run with this flag is a cold run.
    #[arg(long)]
    no_cache: bool,

    /// Enable a provision by name (repeatable). Provisions extend core resolution.
    ///
    /// Valid names: file-relative, workspaces, package-manager, barrels. The name
    /// tsconfig-paths is accepted, has no effect and gives a warning.
    /// Enables the named provision on top of the loaded soll.toml config.
    #[arg(long = "provision")]
    provisions: Vec<String>,

    /// Enable a fact collector by name (repeatable).
    ///
    /// Valid names: jest-mock, dynamic-require, react-lazy.
    /// Adds the named collector to the active set.
    #[arg(long = "collector")]
    collector: Vec<String>,

    /// Disable all provisions and collectors (pure core pipeline).
    ///
    /// Overrides soll.toml and any --provision / --collector flags.
    /// The resulting pipeline uses ExactMatchReducer and the TypeScript replay with no collectors.
    #[arg(long)]
    core_only: bool,

    /// Add `data.tests`: the test files to run, each with its reasons.
    ///
    /// The list is the union of the static answer and the trace rule. The trace
    /// rule selects a test file that has no stored trace or whose traced
    /// inputs changed since the traced run. Record a trace with
    /// `soll audit --record`.
    #[arg(long)]
    trace: bool,

    /// Like `--trace`, with the trace rule alone in `data.tests`.
    #[arg(long)]
    trace_only: bool,

    #[arg(
        long,
        value_enum,
        default_value_t = TaskArg::Typecheck,
        help = "Task the selection is for: typecheck follows every edge, test skips explicit type-only edges and does not prune through barrels"
    )]
    task: TaskArg,

    #[arg(
        long,
        value_enum,
        default_value_t = AffectedFormat::Json,
        conflicts_with_all = ["plugin", "explain"],
        help = "Output format: json prints the envelope, bazel-labels prints one label per Bazel package with an affected file"
    )]
    format: AffectedFormat,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum AffectedFormat {
    Json,
    BazelLabels,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
enum TaskArg {
    Test,
    Typecheck,
}

impl From<TaskArg> for SelectionTask {
    fn from(task: TaskArg) -> Self {
        match task {
            TaskArg::Test => SelectionTask::Test,
            TaskArg::Typecheck => SelectionTask::Typecheck,
        }
    }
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

    /// Comma-separated list of fact collectors to activate.
    ///
    /// Available values: `test-case`, `jest-mock`, `dynamic-require`,
    /// `react-lazy`, `all`, `none`.
    ///
    /// - `all` — activates all four built-in collectors.
    /// - `none` — explicitly disables all collectors (same as omitting the flag).
    /// - Omitting the flag — no collectors run (core import/export only).
    #[arg(long)]
    collectors: Option<String>,

    /// Disable each on-disk cache: the facts cache, the manifest with its
    /// graph and resolution caches, the OID snapshot and the git pack reader.
    ///
    /// The run reads each file from the working tree, parses it fresh and
    /// writes no cache. Use this flag when the result must not depend on an
    /// earlier run. Each run with this flag is a cold run.
    #[arg(long)]
    no_cache: bool,

    /// Enable a provision by name (repeatable).
    #[arg(long = "provision")]
    provisions: Vec<String>,

    /// Enable a fact collector by name (repeatable).
    #[arg(long = "collector")]
    collector: Vec<String>,

    /// Disable all provisions and collectors (pure core pipeline).
    #[arg(long)]
    core_only: bool,

    /// Include untracked files that git does not ignore.
    ///
    /// Without this flag, discovery reads only git-tracked files when a CI
    /// environment is detected. Use this flag to force full file discovery
    /// there too.
    #[arg(long)]
    include_untracked: bool,

    /// Output format: json (default), svg or paths.
    ///
    /// `paths` prints one line per file: `import <path>` for a file that the
    /// inspected file depends on, `importer <path>` for a file that depends
    /// on it. Messages go to stderr. `--output`, `--hide` and `--show` are
    /// errors with this format.
    #[arg(long, default_value = "json")]
    format: String,

    /// Follow at most N edges from the file in each direction.
    ///
    /// Without this flag the traversal follows the full transitive closure.
    /// `--depth 1` returns the direct imports and importers.
    #[arg(long)]
    depth: Option<usize>,

    /// Print at most N lines per direction with `--format paths`.
    ///
    /// The cap applies after the sort. When lines are cut, one line on
    /// stderr gives the counts. Without this flag all lines are printed.
    #[arg(long)]
    max: Option<usize>,

    /// File path for SVG output. Defaults to stdout.
    #[arg(long)]
    output: Option<PathBuf>,

    /// Hide annotation keys from output (comma-separated, repeatable).
    #[arg(long)]
    hide: Vec<String>,

    /// Show only these annotation keys (comma-separated, repeatable).
    #[arg(long)]
    show: Vec<String>,

    /// Exclude edges matching predicate from traversal (repeatable, field=value).
    #[arg(long)]
    exclude: Vec<String>,

    /// Include only edges matching predicate in traversal (repeatable, field=value).
    #[arg(long)]
    include: Vec<String>,
}

fn main() {
    let startup_us = soll_cli::phase_clock::mark_main();
    // One-time migration: remove legacy `.soll/` directory if it exists.
    // All cache data now lives in `.git/soll/` (shared across worktrees).
    if let Ok(cwd) = std::env::current_dir() {
        let legacy_dir = cwd.join(".soll");
        if legacy_dir.is_dir() {
            let _ = std::fs::remove_dir_all(&legacy_dir);
        }
    }

    let cli = Cli::parse();
    let arg_parse_us = soll_cli::phase_clock::since_main_us();
    match cli.command {
        Command::Affected(args) => {
            let format = args.format;
            match run_affected(args, startup_us, arg_parse_us) {
                Ok(exit_code) => process::exit(exit_code),
                Err(e) if format == AffectedFormat::BazelLabels => {
                    eprintln!("soll: {e}");
                    process::exit(1);
                }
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
                    process::exit(1);
                }
            }
        }
        Command::Inspect(args) => {
            if let Err(exit_code) = run_inspect(args) {
                process::exit(exit_code);
            }
        }
        Command::Check(args) => {
            if let Err(exit_code) = run_check(args) {
                process::exit(exit_code);
            }
        }
        Command::Config(args) => {
            if let Err(exit_code) = run_config(args) {
                process::exit(exit_code);
            }
        }
        Command::Diagnose(args) => {
            if let Err(exit_code) = run_diagnose(args) {
                process::exit(exit_code);
            }
        }
        Command::Audit(args) => {
            let json = args.json;
            if let Err(message) = run_audit(args) {
                if json {
                    CliResponse::<AuditReport>::err(vec![CliError {
                        code: "AUDIT_FAILED".to_string(),
                        message,
                        file: None,
                        line: None,
                        column: None,
                        help: None,
                    }])
                    .print();
                } else {
                    eprintln!("soll: {message}");
                }
                process::exit(1);
            }
        }
    }
}

/// Runs the `audit` sub-command.
///
/// Builds the graph, computes the static closure of the test, runs the command
/// under the tracer and prints the report. Returns `Err` when the graph cannot
/// be built, the test is not in the graph, or the command cannot start.
fn run_audit(args: AuditArgs) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|e| format!("cannot determine cwd: {e}"))?;
    let (config, warnings) = SollConfig::load_or_default(&cwd, &OsFs)?;
    print_config_warnings(warnings);
    let generated_config = load_generated_config(&cwd).ok();
    let mut plugin_registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)?;
    if let Some(gc) = generated_config {
        if !gc.files.is_empty() {
            plugin_registry = plugin_registry.replace(GeneratedPlugin::new().with_config(gc));
        }
    }
    let git_cache = open_git_cache(&cwd, false);
    let graph_input = build_graph(
        &cwd,
        None,
        None,
        GraphBuildOptions {
            vfs: &OsFs,
            plugin_registry: &plugin_registry,
            registry_override: None,
            git_cache,
            config,
        },
    )?;
    let root = graph_input.root.clone();
    let mut tests = Vec::new();
    let mut closures = Vec::new();
    for requested in &args.test {
        let test_path = if requested.is_absolute() {
            requested.clone()
        } else {
            cwd.join(requested)
        };
        let test = soll_core::path::RootRelativePath::from_absolute(&test_path, &root)
            .map(|relative| relative.as_str().to_owned())
            .ok_or_else(|| {
                format!(
                    "test file not under workspace root: {}",
                    requested.display()
                )
            })?;
        let closure = static_closure(
            &graph_input.result.graph,
            &graph_input.result.interner,
            &test,
        )
        .ok_or_else(|| format!("test file not in graph: {test}"))?;
        tests.push(test);
        closures.push(closure);
    }

    let session = TraceSession::create()?;
    let batched = tests.len() > 1;
    if batched {
        let mut listed = Vec::new();
        for test in &tests {
            let absolute = root.join(test);
            if let Ok(canonical) = absolute.canonicalize() {
                if canonical != absolute {
                    listed.push(canonical);
                }
            }
            listed.push(absolute);
        }
        write_test_list(session.trace_dir(), &listed)?;
    }
    let run = run_traced(&session, &args.command, &cwd)?;
    let mut roots = vec![root.clone()];
    if let Ok(canonical) = root.canonicalize() {
        if canonical != root {
            roots.push(canonical);
        }
    }
    let trace = batched.then(|| read_trace_in_order(session.trace_dir()));
    let record_lists = match &trace {
        Some(trace) => split_by_test(trace, &roots, &tests),
        None => vec![session.records()],
    };
    let runs: Vec<TestRun> = match &trace {
        Some(trace) => test_runs(trace, &roots, &tests),
        None => Vec::new(),
    };
    if let Err(message) = verify_traces(&tests, &roots, &record_lists, &runs) {
        if args.record {
            forget_tests(&root, &tests)
                .map_err(|e| format!("{message}; cannot remove the stored traces: {e}"))?;
        }
        return Err(message);
    }
    let mut reports = Vec::new();
    for (index, ((test, closure), records)) in tests
        .into_iter()
        .zip(&closures)
        .zip(&record_lists)
        .enumerate()
    {
        let (misses, over_selections, traced_paths) = audit_trace(&test, &roots, closure, records);
        let recorded_inputs = if args.record {
            let complete = runs.get(index).is_none_or(|run| !run.shares_unit);
            let passed = run.exit_code == Some(0) && complete;
            Some(
                record_run(&root, &roots, &test, passed, records)
                    .map_err(|e| format!("cannot record the trace of {test}: {e}"))?,
            )
        } else {
            None
        };
        reports.push(AuditReport {
            test,
            command: args.command.clone(),
            exit_code: run.exit_code,
            incomplete: run.exit_code != Some(0),
            traced_paths,
            misses,
            over_selections,
            recorded_inputs,
        });
    }
    if batched {
        if args.json {
            CliResponse::ok(AuditBatchData { reports }, Vec::new(), Timing::default()).print();
        } else {
            let texts: Vec<String> = reports.iter().map(render_text).collect();
            print!("{}", texts.join("\n"));
        }
    } else if let Some(report) = reports.into_iter().next() {
        if args.json {
            CliResponse::ok(report, Vec::new(), Timing::default()).print();
        } else {
            print!("{}", render_text(&report));
        }
    }
    graph_input.wait_for_flush();
    Ok(())
}

fn verify_traces(
    tests: &[String],
    roots: &[PathBuf],
    record_lists: &[Vec<soll_cli::trace_audit::TraceRecord>],
    runs: &[TestRun],
) -> Result<(), String> {
    for (index, (test, records)) in tests.iter().zip(record_lists).enumerate() {
        check_trace(test, roots, records)?;
        if runs.get(index).is_some_and(|run| !run.started) {
            return Err(format!(
                "no start record of the test file {test}: the batched run did not start it in a traced process"
            ));
        }
    }
    Ok(())
}

/// Runs the `affected` sub-command and returns an exit code.
///
/// Returns `Ok(0)` on success (even when the affected set is empty).
/// Returns `Ok(1)` when `--strict` is set and soft errors are present.
/// Returns `Err(msg)` on a hard failure that prevented graph construction.
fn run_affected(args: AffectedArgs, startup_us: u64, arg_parse_us: u64) -> Result<i32, String> {
    let config_start = Instant::now();
    let cwd = std::env::current_dir().map_err(|e| format!("cannot determine cwd: {e}"))?;

    // Determine files_override from --files flag.
    let files_override = if args.files.is_empty() {
        None
    } else {
        Some(args.files.clone())
    };

    // Build a fact collector registry override from the --collectors flag.
    // When --collectors is explicitly passed, it overrides the plugin-derived
    // fact registry for backwards compatibility.
    let registry_override = build_registry_from_flag(args.collectors.as_deref());

    // Build the import graph using the shared build_graph helper.
    // Skip base_ref when --changed is explicitly provided: the caller already
    // knows which files changed, so the tree diff is wasted work.
    let base_ref = if args.changed.is_empty() {
        args.base.as_deref()
    } else {
        None
    };

    // Use GitTracked mode when --base or --changed is provided: these are
    // CI-like invocations where only committed files are relevant. Skipping
    // the untracked-file subprocess saves ~50-100ms.
    // The --include-untracked flag overrides this, forcing full discovery
    // even in CI-like mode (useful when local untracked files must be included).
    let mode = if args.include_untracked {
        soll_discovery::types::DiscoveryMode::GitAll
    } else if args.base.is_some() || !args.changed.is_empty() {
        soll_discovery::types::DiscoveryMode::GitTracked
    } else {
        soll_discovery::types::DiscoveryMode::Auto
    };
    let base_config = match SollConfig::load_or_default(&cwd, &OsFs) {
        Ok(loaded) => loaded,
        Err(e) if args.format == AffectedFormat::BazelLabels => return Err(e),
        Err(e) => return Ok(invalid_config(e)),
    };
    let (mut config, mut warnings) = merge_config(
        base_config,
        &args.provisions,
        &args.collector,
        args.core_only,
    )?;

    // Apply --enable flags (additional provisions on top of --provision).
    for name in &args.enable {
        warnings.extend(config.enable_provision(name)?);
    }
    print_config_warnings(warnings);

    // Capture manifest-deopt config before config is moved into build_graph.
    let manifest_deopt_enabled = config.affected.manifest_deopt;

    // Build the plugin registry with defaults and config-driven overrides.
    // Load generated plugin config from the raw TOML (if present) so the
    // collector and reducer are wired into the pipeline.
    let generated_config = load_generated_config(&cwd).ok();
    let mut plugin_registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)?;
    if let Some(gc) = generated_config {
        if !gc.files.is_empty() {
            plugin_registry = plugin_registry.replace(GeneratedPlugin::new().with_config(gc));
        }
    }

    let config_load_us = config_start.elapsed().as_micros() as u64;
    let git_cache_start = Instant::now();
    let git_cache = open_git_cache(&cwd, args.no_cache);
    let git_cache_open_us = git_cache_start.elapsed().as_micros() as u64;
    let pack_vfs_start = Instant::now();
    let pack_vfs = if args.no_cache {
        None
    } else {
        soll_discovery::GitPackVfs::from_head(&cwd)
    };
    let pack_vfs_us = pack_vfs_start.elapsed().as_micros() as u64;
    let vfs: &dyn Vfs = match &pack_vfs {
        Some(pv) => pv,
        None => &OsFs,
    };
    let overlay_policy = if files_override.is_some() {
        OverlayPolicy::Disabled
    } else if plugin_registry.reads_other_files() {
        OverlayPolicy::Blocked(OverlayFallback::GeneratedPlugin)
    } else {
        OverlayPolicy::Seeds(
            args.changed
                .iter()
                .filter_map(|path| {
                    soll_core::path::RootRelativePath::from_absolute(&cwd.join(path), &cwd)
                })
                .map(|relative| relative.as_str().to_owned())
                .collect(),
        )
    };
    let graph_input = build_graph_with_overlay(
        &cwd,
        files_override,
        base_ref,
        mode,
        GraphBuildOptions {
            vfs,
            plugin_registry: &plugin_registry,
            registry_override,
            git_cache,
            config,
        },
        overlay_policy,
        args.plugin.is_none().then(|| RestoreRequest {
            candidates: args
                .changed
                .iter()
                .filter_map(|path| {
                    soll_core::path::RootRelativePath::from_absolute(&cwd.join(path), &cwd)
                })
                .map(|relative| relative.as_str().to_owned())
                .collect(),
            revision: args.base.clone(),
        }),
    )?;
    let overlay_dirty = graph_input.overlay_dirty;
    let overlay_fallback = graph_input.overlay_fallback.map(OverlayFallback::as_str);

    let flush_handle = graph_input.flush_handle;
    let snapshot = graph_input.snapshot;
    let mut build_result = graph_input.result;
    let timing = graph_input.timing;
    let changed_files_start = Instant::now();

    // Determine the changed files (seed set for affected-set BFS).
    let changed_file_paths: Vec<PathBuf> = if !args.changed.is_empty() {
        args.changed.clone()
    } else {
        snapshot.changed_files.unwrap_or_default()
    };
    if args.plugin.is_some() {
        mark_entry_point_manifests(
            &mut build_result,
            &changed_file_paths,
            args.base.as_deref(),
            &graph_input.root,
            &cwd,
        );
    }
    let graph = &build_result.graph;
    let interner = &build_result.interner;

    // Resolve changed packages / deopts from the authoritative changed-file
    // set (either explicit --changed paths or git-discovered files from --base).
    // Manifest auto-detection (F-1) is gated solely by `[affected] manifest-deopt`
    // in soll.toml — there is no CLI flag.
    let deopts_start = Instant::now();
    let task: SelectionTask = args.task.into();
    let root_relative_changed = root_relative_paths(&changed_file_paths, &graph_input.root, &cwd);
    let (changed_packages, deopts) = resolve_changed_packages(
        &root_relative_changed,
        args.base.as_deref(),
        manifest_deopt_enabled,
        &graph_input.root,
    );
    let bazel_changes =
        soll_lockfile::manifest::bazel_changes_in(&graph_input.root, &root_relative_changed);
    let deopts_us = deopts_start.elapsed().as_micros() as u64;

    let (warning_diagnostics, error_diagnostics): (Vec<&Diagnostic>, Vec<&Diagnostic>) =
        build_result
            .diagnostics
            .diagnostics()
            .iter()
            .partition(|d| is_selection_neutral(d));
    let mut warnings: Vec<CliError> = warning_diagnostics
        .into_iter()
        .map(cli_error_of_diagnostic)
        .collect();
    let mut errors: Vec<CliError> = error_diagnostics
        .into_iter()
        .map(cli_error_of_diagnostic)
        .collect();

    // Resolve changed file paths to FileIds via the interner.
    // FileIds are interned with root-relative paths, so we must convert
    // each changed file to a root-relative path before looking it up.
    let mut changed_ids: Vec<soll_core::FileId> = Vec::new();
    let mut changed_root_relative: Vec<String> = Vec::new();
    let mut unresolved_deleted = false;
    let directory_dependents = DirectoryDependents::of(graph);
    for path in &changed_file_paths {
        let abs = if path.is_absolute() {
            path.clone()
        } else {
            cwd.join(path)
        };
        let root_relative =
            soll_core::path::RootRelativePath::from_absolute(&abs, &graph_input.root);
        changed_root_relative.extend(root_relative.iter().map(|rel| rel.as_str().to_string()));
        match root_relative {
            Some(rel) => match interner.lookup(rel.as_str()) {
                Some(id) => {
                    let file_id = soll_core::FileId::new(id);
                    let restored_path = graph_input
                        .restored
                        .iter()
                        .find(|restored| restored.path == rel.as_str());
                    let unknown_and_unused = restored_path.is_some_and(|restored| {
                        !restored.in_revision
                            && graph.imported_by(file_id).next().is_none()
                            && !directory_dependents.covers(rel.as_str())
                    });
                    if unknown_and_unused {
                        unresolved_deleted = true;
                        errors.push(CliError {
                            code: "CHANGED_FILE_NOT_IN_GRAPH".to_string(),
                            message: format!("changed file not in graph: {}", path.display()),
                            file: Some(path.display().to_string()),
                            line: None,
                            column: None,
                            help: Some(
                                "the path has no file, no content at the revision and no importer, so soll cannot tell what it affected; pass --base with a revision that has the file"
                                    .to_string(),
                            ),
                        });
                    } else {
                        if restored_path.is_some_and(|restored| !restored.in_revision) {
                            warnings.push(CliError {
                                code: "DELETED_FILE_NOT_IN_REVISION".to_string(),
                                message: format!(
                                    "deleted file {} has no content at {}: its exports are unknown, so every file that imports it is selected",
                                    rel.as_str(),
                                    args.base.as_deref().unwrap_or("HEAD"),
                                ),
                                file: Some(rel.as_str().to_string()),
                                line: None,
                                column: None,
                                help: None,
                            });
                        }
                        changed_ids.push(file_id);
                    }
                }
                None if directory_dependents.covers(rel.as_str()) && abs.is_file() => {}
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
            },
            None => {
                errors.push(CliError {
                    code: "CHANGED_FILE_NOT_IN_GRAPH".to_string(),
                    message: format!("changed file not under workspace root: {}", path.display()),
                    file: Some(path.display().to_string()),
                    line: None,
                    column: None,
                    help: None,
                });
            }
        }
    }

    if unresolved_deleted {
        if args.format == AffectedFormat::BazelLabels {
            for error in &errors {
                eprintln!("soll: {}", error.message);
            }
        } else {
            CliResponse::<AffectedData>::err(errors).print();
        }
        if let Some(handle) = flush_handle {
            let _ = handle.join();
        }
        return Ok(1);
    }

    // Compute the affected set from changed files and changed packages — time it.
    let affected_start = Instant::now();
    let changed_files_us = (affected_start - changed_files_start)
        .as_micros()
        .saturating_sub(deopts_us as u128) as u64;
    let dirty_ids: std::collections::HashSet<soll_core::FileId> = overlay_dirty
        .iter()
        .map(String::as_str)
        .chain(
            graph_input
                .restored
                .iter()
                .map(|restored| restored.path.as_str()),
        )
        .filter_map(|path| interner.lookup(path))
        .map(soll_core::FileId::new)
        .collect();
    let restored_ids: std::collections::HashSet<soll_core::FileId> = graph_input
        .restored
        .iter()
        .filter_map(|restored| interner.lookup(&restored.path))
        .map(soll_core::FileId::new)
        .collect();
    let mut affected = AffectedSet::compute_with_deps_overlaid(
        &changed_ids,
        &changed_packages,
        &dirty_ids,
        graph,
        task,
    );
    if !changed_file_paths.is_empty() {
        add_files_that_reach_taint(&mut affected, graph);
        directory_dependents.add_readers_of_changed(
            &mut affected,
            graph,
            interner,
            &changed_root_relative,
            args.task.into(),
        );
    }

    // Conservative-deopt safety net (F-1): a manifest change that could not
    // be diffed precisely must never leave the affected set empty. Union in
    // every file covered by each deopt's scope (workspace or package-prefix)
    // on top of the BFS result, rather than pruning. `apply_deopts` is shared
    // with the napi bindings so both paths resolve deopt scopes identically.
    let applied_deopts = affected.apply_deopts_with_packages(
        graph,
        &deopts,
        &|dir| soll_lockfile::manifest::is_bazel_package_dir(&graph_input.root, dir),
        task,
    );
    let affected_ms = affected_start.elapsed().as_millis() as u64;
    let affected_us = affected_start.elapsed().as_micros() as u64;

    let phase_timing = move |mut t: Timing| -> Timing {
        t.phases.startup_us = startup_us;
        t.phases.arg_parse_us = arg_parse_us;
        t.phases.config_load_us = config_load_us;
        t.phases.git_cache_open_us = git_cache_open_us;
        t.phases.pack_vfs_us = pack_vfs_us;
        t.phases.changed_files_us = changed_files_us;
        t.phases.deopts_us = deopts_us;
        t.phases.affected_us = affected_us;
        t.overlay_fallback = overlay_fallback;
        t
    };

    // Plugin projection dispatch: when a plugin name is provided, delegate to
    // the plugin's affected projection instead of building the standard file list.
    if let Some(plugin_name) = &args.plugin {
        let plugin = plugin_registry.get(plugin_name).ok_or_else(|| {
            format!(
                "unknown plugin '{}'. Available: {}",
                plugin_name,
                plugin_registry.enabled_names().join(", ")
            )
        })?;
        let facts = FactsMap::new();
        let projection_ctx = soll_plugin::traits::ProjectionContext {
            graph,
            affected: Some(&affected),
            facts: &facts,
            interner,
            inspected_file: None,
            root: &graph_input.root,
            changed_paths: &changed_root_relative,
        };
        match plugin.affected_projection(&projection_ctx)? {
            Some(data) => {
                let json_value = serde_json::to_value(&*data).map_err(|e| e.to_string())?;
                let envelope = serde_json::json!({
                    "ok": true,
                    "data": json_value,
                    "errors": errors.iter().map(|e| serde_json::to_value(e).unwrap()).collect::<Vec<_>>(),
                    "warnings": warnings.iter().map(|w| serde_json::to_value(w).unwrap()).collect::<Vec<_>>(),
                    "timing": serde_json::to_value(phase_timing(timing_to_output(&timing, affected_ms))).unwrap(),
                });
                print_envelope(envelope);
            }
            None => {
                return Err(format!(
                    "plugin '{}' does not support affected projections",
                    plugin_name
                ));
            }
        }
        if let Some(handle) = flush_handle {
            let _ = handle.join();
        }
        return Ok(if args.strict && !errors.is_empty() {
            1
        } else {
            0
        });
    }

    if args.format == AffectedFormat::BazelLabels {
        let result = soll_cli::bazel_labels::affected_bazel_labels(
            &affected,
            &deopts,
            &bazel_changes,
            graph,
            &graph_input.root,
        );
        for label in &result.labels {
            println!("{label}");
        }
        if result.unpackaged > 0 {
            eprintln!(
                "soll: {} affected file(s) have no Bazel package",
                result.unpackaged
            );
        }
        if let Some(handle) = flush_handle {
            let _ = handle.join();
        }
        for error in &errors {
            eprintln!("soll: {}", error.message);
        }
        return Ok(if args.strict && !errors.is_empty() {
            1
        } else {
            0
        });
    }

    let output_start = Instant::now();

    // Build the files list — always annotated, with optional explain reason.
    let files: Vec<AffectedFileEntry> = if args.explain {
        let explained = explain_affected(
            &changed_ids,
            &changed_packages,
            graph,
            interner,
            &cwd,
            args.explain_depth,
            task,
        );
        let mut entries: Vec<AffectedFileEntry> = explained
            .into_iter()
            .filter(|(fid, _)| !restored_ids.contains(fid))
            .map(|(fid, reason)| {
                let path = resolve_path(fid, graph, interner, &cwd);
                let mut annotations = annotations_for_file(fid, graph);
                if let Some(affected_jobs) = compute_affected_jobs(
                    fid,
                    graph,
                    &affected,
                    &changed_ids,
                    args.base.as_deref(),
                    &graph_input.root,
                ) {
                    annotations.insert(
                        "gha.affected_jobs".to_string(),
                        serde_json::to_value(&affected_jobs).unwrap(),
                    );
                }
                AffectedFileEntry {
                    path,
                    annotations,
                    reason: Some(reason),
                }
            })
            .collect();
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        entries
    } else {
        let mut entries: Vec<AffectedFileEntry> = affected
            .all_files()
            .iter()
            .filter(|fid| !restored_ids.contains(fid))
            .map(|&fid| {
                let path = resolve_path(fid, graph, interner, &cwd);
                let mut annotations = annotations_for_file(fid, graph);
                if let Some(affected_jobs) = compute_affected_jobs(
                    fid,
                    graph,
                    &affected,
                    &changed_ids,
                    args.base.as_deref(),
                    &graph_input.root,
                ) {
                    annotations.insert(
                        "gha.affected_jobs".to_string(),
                        serde_json::to_value(&affected_jobs).unwrap(),
                    );
                }
                AffectedFileEntry {
                    path,
                    annotations,
                    reason: None,
                }
            })
            .collect();
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        entries
    };

    // Build changed_files as Vec<AffectedFileEntry> with annotations from graph nodes.
    let changed_file_entries: Vec<AffectedFileEntry> = changed_ids
        .iter()
        .map(|&fid| {
            let path = resolve_path(fid, graph, interner, &graph_input.root);
            let annotations = annotations_for_file(fid, graph);
            AffectedFileEntry {
                path,
                annotations,
                reason: None,
            }
        })
        .collect();

    let changed_package_strings: Vec<String> = changed_packages.iter().cloned().collect();

    let deopt_infos: Vec<DeoptInfo> = applied_deopts.into_iter().map(DeoptInfo::from).collect();

    let data = AffectedData {
        files,
        changed_files: changed_file_entries,
        changed_packages: changed_package_strings,
        node_count: graph.node_count(),
        edge_count: graph.edge_count(),
        deopts: deopt_infos,
        bazel_changes,
    };

    let has_errors = !errors.is_empty();

    let trace_tests: Option<Vec<TestSelection>> = if args.trace || args.trace_only {
        let mode = if args.trace_only {
            SelectionMode::TraceOnly
        } else {
            SelectionMode::Union
        };
        let static_selected: std::collections::HashSet<String> = affected
            .all_files()
            .iter()
            .filter_map(|&fid| graph.node(fid))
            .map(|node| node.path.as_str().to_owned())
            .collect();
        let graph_paths = graph.nodes_by_path().map(|node| node.path.as_str());
        Some(
            select_tests(&graph_input.root, graph_paths, &static_selected, mode)
                .map_err(|e| format!("cannot read the trace store: {e}"))?,
        )
    } else {
        None
    };
    let timing_output = phase_timing(timing_to_output(&timing, affected_ms));
    match trace_tests {
        Some(tests) => CliResponse::ok(
            TracedAffectedData {
                affected: data,
                tests,
            },
            errors,
            timing_output,
        )
        .with_warnings(warnings)
        .print_timed(output_start),
        None => CliResponse::ok(data, errors, timing_output)
            .with_warnings(warnings)
            .print_timed(output_start),
    }

    // Wait for the background cache flush to finish before the process exits.
    if let Some(handle) = flush_handle {
        let _ = handle.join();
    }

    let exit_code = if args.strict && has_errors { 1 } else { 0 };
    process::exit(exit_code)
}

fn cli_error_of_diagnostic(diagnostic: &Diagnostic) -> CliError {
    let generic = CliError {
        code: "DIAGNOSTIC".to_string(),
        message: diagnostic.message.clone(),
        file: diagnostic.file.clone(),
        line: diagnostic.location.map(|l| l.line),
        column: diagnostic.location.map(|l| l.column),
        help: None,
    };
    if is_python_report(diagnostic) {
        CliError {
            code: screaming_snake_case(&format!("{:?}", diagnostic.code)),
            help: diagnostic.help.clone(),
            ..generic
        }
    } else {
        generic
    }
}

fn screaming_snake_case(camel_case: &str) -> String {
    let mut words = String::new();
    for (index, character) in camel_case.chars().enumerate() {
        if character.is_uppercase() && index > 0 {
            words.push('_');
        }
        words.push(character.to_ascii_uppercase());
    }
    words
}

/// Runs the `check` sub-command.
///
/// Builds the full import graph with auto-discovery, creates an affected set
/// containing **all** graph nodes, and runs the named plugin's affected
/// projection. The result is printed as a JSON envelope with `ok`, `data`,
/// and `errors` fields. With `--strict`, exits with code 1 when the plugin
/// projection's `stale` array is non-empty.
///
/// Returns `Ok(())` on success, `Err(exit_code)` on failure.
fn run_check(args: CheckArgs) -> Result<(), i32> {
    let cwd = std::env::current_dir().map_err(|e| {
        eprintln!("error: cannot determine cwd: {e}");
        1i32
    })?;

    // Load config from soll.toml (or default if missing).
    let (config, warnings) = SollConfig::load_or_default(&cwd, &OsFs).map_err(invalid_config)?;
    print_config_warnings(warnings);

    // Build the plugin registry with defaults and config-driven overrides.
    // Load generated plugin config from the raw TOML (if present) so the
    // collector and reducer are wired into the pipeline.
    let generated_config = load_generated_config(&cwd).ok();
    let mut plugin_registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)
        .map_err(invalid_config)?;
    if let Some(gc) = generated_config {
        if !gc.files.is_empty() {
            plugin_registry = plugin_registry.replace(GeneratedPlugin::new().with_config(gc));
        }
    }

    // Look up the requested plugin by name.
    let plugin = plugin_registry.get(&args.plugin).ok_or_else(|| {
        let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
            code: "UNKNOWN_PLUGIN".to_string(),
            message: format!(
                "unknown plugin '{}'. Available: {}",
                args.plugin,
                plugin_registry.enabled_names().join(", ")
            ),
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        response.print();
        1i32
    })?;

    // Build the full graph with auto-discovery (no files_override, no base_ref).
    let git_cache = open_git_cache(&cwd, args.no_cache);
    let graph_input = build_graph(
        &cwd,
        None,
        None,
        GraphBuildOptions {
            vfs: &OsFs,
            plugin_registry: &plugin_registry,
            registry_override: None,
            git_cache,
            config,
        },
    )
    .map_err(|e| {
        let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
            code: "GRAPH_BUILD_FAILED".to_string(),
            message: e,
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        response.print();
        1i32
    })?;

    let flush_handle = graph_input.flush_handle;
    let graph = &graph_input.result.graph;
    let interner = &graph_input.result.interner;
    let timing = &graph_input.timing;

    // Collect soft errors from the graph build diagnostics.
    let errors: Vec<CliError> = graph_input
        .result
        .diagnostics
        .diagnostics()
        .iter()
        .map(|d| CliError {
            code: "DIAGNOSTIC".to_string(),
            message: d.message.clone(),
            file: d.file.clone(),
            line: d.location.map(|l| l.line),
            column: d.location.map(|l| l.column),
            help: None,
        })
        .collect();

    // Create an affected set containing ALL nodes in the graph. The check
    // command examines every generated file, not just those reachable from
    // a set of changed files.
    let all_file_ids: Vec<soll_core::FileId> =
        graph.nodes_by_path().map(|node| node.file_id).collect();
    let affected = AffectedSet::compute(&all_file_ids, graph, SelectionTask::default());

    // Run the plugin's affected projection.
    let facts = FactsMap::new();
    let projection_ctx = soll_plugin::traits::ProjectionContext {
        graph,
        affected: Some(&affected),
        facts: &facts,
        interner,
        inspected_file: None,
        root: &graph_input.root,
        changed_paths: &[],
    };

    let projection = plugin
        .affected_projection(&projection_ctx)
        .map_err(invalid_config)?
        .ok_or_else(|| {
            let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
                code: "NO_PROJECTION".to_string(),
                message: format!(
                    "plugin '{}' does not support affected projections",
                    args.plugin
                ),
                file: None,
                line: None,
                column: None,
                help: None,
            }]);
            response.print();
            1i32
        })?;

    // Serialize the projection data to a JSON value for envelope construction.
    let json_value = serde_json::to_value(&*projection).map_err(|e| {
        eprintln!("error: failed to serialize projection: {e}");
        1i32
    })?;

    // Check for stale entries when --strict is set.
    let has_stale = json_value
        .get("stale")
        .and_then(|v| v.as_array())
        .is_some_and(|arr| !arr.is_empty());

    // Build and print the JSON envelope.
    let envelope = serde_json::json!({
        "ok": true,
        "data": json_value,
        "errors": errors.iter().map(|e| serde_json::to_value(e).unwrap()).collect::<Vec<_>>(),
        "timing": serde_json::to_value(timing_to_output(timing, 0)).unwrap(),
    });
    print_envelope(envelope);

    // Wait for the background cache flush to finish before the process exits.
    if let Some(handle) = flush_handle {
        let _ = handle.join();
    }

    if args.strict && has_stale {
        return Err(1);
    }

    Ok(())
}

/// Runs the `inspect` sub-command.
///
/// Builds the full import graph via [`build_graph`] with auto-discovery,
/// delegates to [`soll_cli_inspect::inspect()`] for transitive traversal,
/// and prints a [`CliResponse<InspectData>`] JSON envelope. Returns
/// `Err(1)` on `FILE_NOT_FOUND`, validation errors, or when `--strict`
/// is set and errors are non-empty.
fn run_inspect(args: InspectArgs) -> Result<(), i32> {
    let cwd = std::env::current_dir().map_err(|e| {
        eprintln!("error: cannot determine cwd: {e}");
        1i32
    })?;

    let reporter = InspectReporter::for_format(&args.format);

    if args.max.is_some() && !reporter.paths_mode {
        eprintln!("error: --max needs --format paths");
        return Err(1);
    }

    if reporter.paths_mode {
        let ignored = [
            ("--output", args.output.is_some()),
            ("--hide", !args.hide.is_empty()),
            ("--show", !args.show.is_empty()),
        ];
        if let Some((flag, _)) = ignored.iter().find(|(_, given)| *given) {
            eprintln!("error: {flag} does not apply to --format paths");
            return Err(1);
        }
    }

    // Validate mutual exclusivity of --hide/--show and --exclude/--include.
    if !args.hide.is_empty() && !args.show.is_empty() {
        let response: CliResponse<InspectData> = CliResponse::err(vec![CliError {
            code: "INVALID_ARGS".to_string(),
            message: "--hide and --show are mutually exclusive".to_string(),
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        reporter.report_failure(&response);
        return Err(1);
    }
    if !args.exclude.is_empty() && !args.include.is_empty() {
        let response: CliResponse<InspectData> = CliResponse::err(vec![CliError {
            code: "INVALID_ARGS".to_string(),
            message: "--exclude and --include are mutually exclusive".to_string(),
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        reporter.report_failure(&response);
        return Err(1);
    }

    // Parse the output format.
    let format = match args.format.as_str() {
        "json" => OutputFormat::Json,
        "svg" => OutputFormat::Svg,
        "paths" => OutputFormat::Paths,
        other => {
            let response: CliResponse<InspectData> = CliResponse::err(vec![CliError {
                code: "INVALID_ARGS".to_string(),
                message: format!("unknown format '{other}': expected 'json', 'svg' or 'paths'"),
                file: None,
                line: None,
                column: None,
                help: None,
            }]);
            reporter.report_failure(&response);
            return Err(1);
        }
    };

    // Parse display filter from --hide/--show flags.
    let display_filter = if !args.hide.is_empty() {
        DisplayFilter::Hide(args.hide)
    } else if !args.show.is_empty() {
        DisplayFilter::Show(args.show)
    } else {
        DisplayFilter::All
    };

    // Parse structural filter from --exclude/--include flags.
    let structural_filter = if !args.exclude.is_empty() {
        let predicates: Vec<_> = args
            .exclude
            .iter()
            .map(|s| soll_cli_inspect::filter::parse_predicate(s))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                let response: CliResponse<InspectData> = CliResponse::err(vec![CliError {
                    code: "INVALID_ARGS".to_string(),
                    message: e,
                    file: None,
                    line: None,
                    column: None,
                    help: None,
                }]);
                reporter.report_failure(&response);
                1i32
            })?;
        StructuralFilter::Exclude(predicates)
    } else if !args.include.is_empty() {
        let predicates: Vec<_> = args
            .include
            .iter()
            .map(|s| soll_cli_inspect::filter::parse_predicate(s))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                let response: CliResponse<InspectData> = CliResponse::err(vec![CliError {
                    code: "INVALID_ARGS".to_string(),
                    message: e,
                    file: None,
                    line: None,
                    column: None,
                    help: None,
                }]);
                reporter.report_failure(&response);
                1i32
            })?;
        StructuralFilter::Include(predicates)
    } else {
        StructuralFilter::All
    };

    let options = InspectOptions {
        format,
        output_path: args.output,
        display_filter,
        structural_filter,
        max_depth: args.depth,
    };

    // Build a fact collector registry override from the --collectors flag.
    let registry_override = build_registry_from_flag(args.collectors.as_deref());

    // Load config from soll.toml (or default if missing), then merge CLI flags.
    let base_config = SollConfig::load_or_default(&cwd, &OsFs).map_err(|e| {
        let response: CliResponse<InspectData> = CliResponse::err(vec![CliError {
            code: "INVALID_CONFIG".to_string(),
            message: e,
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        reporter.report_failure(&response);
        1i32
    })?;
    let (config, warnings) = merge_config(
        base_config,
        &args.provisions,
        &args.collector,
        args.core_only,
    )
    .map_err(|e| {
        let response: CliResponse<InspectData> = CliResponse::err(vec![CliError {
            code: "INVALID_CONFIG".to_string(),
            message: e,
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        reporter.report_failure(&response);
        1i32
    })?;
    print_config_warnings(warnings);

    // Build the plugin registry with defaults and config-driven overrides.
    let generated_config_inspect = load_generated_config(&cwd).ok();
    let mut plugin_registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)
        .map_err(invalid_config)?;
    if let Some(gc) = generated_config_inspect {
        if !gc.files.is_empty() {
            plugin_registry = plugin_registry.replace(GeneratedPlugin::new().with_config(gc));
        }
    }

    // Build the full graph using auto-discovery (no files_override, no base_ref).
    let git_cache = open_git_cache(&cwd, args.no_cache);
    let pack_vfs = if args.no_cache {
        None
    } else {
        soll_discovery::GitPackVfs::from_head(&cwd)
    };
    let vfs: &dyn Vfs = match &pack_vfs {
        Some(pv) => pv,
        None => &OsFs,
    };
    let mode = if args.include_untracked {
        soll_discovery::types::DiscoveryMode::GitAll
    } else {
        soll_discovery::types::DiscoveryMode::Auto
    };
    let graph_input = build_graph_with_mode(
        &cwd,
        None,
        None,
        mode,
        GraphBuildOptions {
            vfs,
            plugin_registry: &plugin_registry,
            registry_override,
            git_cache,
            config,
        },
    )
    .map_err(|e| {
        let response: CliResponse<InspectData> = CliResponse::err(vec![CliError {
            code: "DISCOVERY_FAILED".to_string(),
            message: e,
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        reporter.report_failure(&response);
        1i32
    })?;

    let flush_handle_inspect = graph_input.flush_handle;
    let file_str = args.file.to_string_lossy();

    // Check if the "file" argument is actually a plugin name. If a registered
    // plugin matches, run its inspect projection instead of file-level inspect.
    if let Some(plugin) = plugin_registry.get(&file_str) {
        if reporter.paths_mode {
            eprintln!("error: '{file_str}' is a plugin name; --format paths needs a file");
            return Err(1);
        }
        let facts = FactsMap::new();
        let projection_ctx = soll_plugin::traits::ProjectionContext {
            graph: &graph_input.result.graph,
            affected: None,
            facts: &facts,
            interner: &graph_input.result.interner,
            inspected_file: None,
            root: &graph_input.root,
            changed_paths: &[],
        };
        let build_errors: Vec<serde_json::Value> = graph_input
            .result
            .diagnostics
            .diagnostics()
            .iter()
            .map(|d| {
                serde_json::json!({
                    "code": "DIAGNOSTIC",
                    "message": d.message,
                    "file": d.file,
                    "line": d.location.map(|l| l.line),
                    "column": d.location.map(|l| l.column),
                })
            })
            .collect();
        match plugin.inspect_projection(&projection_ctx) {
            Some(data) => {
                let json_value = serde_json::to_value(&*data).map_err(|_| 1i32)?;
                let envelope = serde_json::json!({
                    "ok": true,
                    "data": json_value,
                    "errors": build_errors,
                    "timing": {},
                });
                print_envelope(envelope);
            }
            None => {
                let response: CliResponse<InspectData> = CliResponse::err(vec![CliError {
                    code: "NO_PROJECTION".to_string(),
                    message: format!("plugin '{}' does not support inspect projections", file_str),
                    file: None,
                    line: None,
                    column: None,
                    help: None,
                }]);
                reporter.report_failure(&response);
                return Err(1);
            }
        }
        if let Some(handle) = flush_handle_inspect {
            let _ = handle.join();
        }
        return Ok(());
    }

    if reporter.paths_mode {
        return run_inspect_paths(
            &file_str,
            &cwd,
            &graph_input.result,
            &options,
            args.max,
            args.strict,
            flush_handle_inspect,
        );
    }

    // Delegate to the new soll_cli_inspect::inspect() API.
    let (data, inspect_errors) =
        soll_cli_inspect::inspect(&file_str, &cwd, &graph_input.result, &options);

    // Convert InspectError to CliError at the boundary.
    let mut errors: Vec<CliError> = inspect_errors
        .into_iter()
        .map(|ie| CliError {
            code: ie.code,
            message: ie.message,
            file: ie.file,
            line: ie.line,
            column: ie.column,
            help: ie.help,
        })
        .collect();

    // Include build diagnostics (parse-skipped warnings, etc.) in the output.
    for d in graph_input.result.diagnostics.diagnostics() {
        errors.push(CliError {
            code: "DIAGNOSTIC".to_string(),
            message: d.message.clone(),
            file: d.file.clone(),
            line: d.location.map(|l| l.line),
            column: d.location.map(|l| l.column),
            help: None,
        });
    }

    let has_errors = !errors.is_empty();
    let ok = data.is_some();

    // Inspect has no affected-set computation, so affected_ms is 0.
    let timing = timing_to_output(&graph_input.timing, 0);

    match options.format {
        OutputFormat::Svg => {
            if let Some(ref inspect_data) = data {
                let svg_output = soll_cli_inspect::svg::render_svg(inspect_data);
                if let Some(ref path) = options.output_path {
                    std::fs::write(path, &svg_output).map_err(|e| {
                        eprintln!("error: cannot write SVG to {}: {e}", path.display());
                        1i32
                    })?;
                } else {
                    print!("{svg_output}");
                }
            } else {
                // File not found — still print JSON error envelope.
                CliResponse::<InspectData>::err(errors).print();
                return Err(1);
            }
        }
        OutputFormat::Paths => {}
        OutputFormat::Json => {
            if ok {
                CliResponse::ok(data, errors, timing).print();
            } else {
                CliResponse::<InspectData>::err(errors).print();
                return Err(1);
            }
        }
    }

    // Wait for the background cache flush to finish before the process exits.
    if let Some(handle) = flush_handle_inspect {
        let _ = handle.join();
    }

    if args.strict && has_errors {
        return Err(1);
    }
    Ok(())
}

/// Reports inspect failures in the shape of the chosen output format.
///
/// The JSON envelope goes to stdout. In `paths` mode, stdout carries only
/// records, so each error goes to stderr as one line.
#[derive(Clone, Copy)]
struct InspectReporter {
    paths_mode: bool,
}

impl InspectReporter {
    fn for_format(format: &str) -> Self {
        Self {
            paths_mode: format == "paths",
        }
    }

    fn report_failure(&self, response: &CliResponse<InspectData>) {
        if !self.paths_mode {
            response.print();
            return;
        }
        for e in &response.errors {
            eprintln!("error: {}", e.message);
        }
    }
}

/// Prints the `--format paths` output of the `inspect` sub-command.
///
/// Writes one record per file to stdout. Writes the `--max` cut counts and
/// the diagnostics note to stderr. Returns `Err(1)` when the file is not in
/// the graph, or when `strict` is set and the build has diagnostics.
fn run_inspect_paths(
    file: &str,
    cwd: &Path,
    graph: &soll_graph::GraphBuildResult,
    options: &InspectOptions,
    max: Option<usize>,
    strict: bool,
    flush_handle: Option<std::thread::JoinHandle<()>>,
) -> Result<(), i32> {
    let Some(mut lists) = soll_cli_inspect::paths::inspect_paths(
        file,
        cwd,
        graph,
        &options.structural_filter,
        options.max_depth,
    ) else {
        eprintln!("error: file '{file}' not found in the import graph");
        return Err(1);
    };
    let omitted = lists.cap(max.unwrap_or(usize::MAX));
    let mut out = String::new();
    for path in &lists.imports {
        out.push_str(&format!("import {path}\n"));
    }
    for path in &lists.importers {
        out.push_str(&format!("importer {path}\n"));
    }
    let _ = std::io::Write::write_all(&mut std::io::stdout().lock(), out.as_bytes());
    if let Some(max) = max {
        if omitted.imports + omitted.importers > 0 {
            eprintln!(
                "soll: {} more import(s) and {} more importer(s) not printed (--max {max})",
                omitted.imports, omitted.importers
            );
        }
    }
    let diagnostics = graph.diagnostics.diagnostics();
    if !diagnostics.is_empty() {
        eprintln!(
            "note: {} diagnostics; run without --format paths to read them",
            diagnostics.len()
        );
    }
    if let Some(handle) = flush_handle {
        let _ = handle.join();
    }
    if strict && !diagnostics.is_empty() {
        return Err(1);
    }
    Ok(())
}

/// Runs the `diagnose` sub-command.
///
/// Builds the import graph with all provisions and collectors enabled,
/// using [`Pipeline::execute_with_attribution`] to track which reducers
/// resolved specifiers. Generates a recommended `soll.toml` based
/// on what the project actually needs.
fn run_diagnose(args: DiagnoseArgs) -> Result<(), i32> {
    let cwd = std::env::current_dir().map_err(|e| {
        eprintln!("error: cannot determine cwd: {e}");
        1i32
    })?;

    // Build with all provisions to detect what the project needs.
    let config = SollConfig::all_provisions();

    // Build the plugin registry with all defaults for full detection.
    let plugin_registry = PluginRegistry::new().with_defaults();

    let inputs = DiagnoseInputs::discover(&cwd, &OsFs).map_err(|e| {
        eprintln!("error: {e}");
        1i32
    })?;
    let build = inputs.build_diagnose(&cwd, &OsFs, &plugin_registry, config);

    let diagnose_result = DiagnoseResult::from_attribution(&build.attribution, &build.result.graph);
    let contributions = measure_plugin_contributions(
        &cwd,
        &OsFs,
        &inputs,
        &build.result.graph,
        &diagnose_result.plugins_with_specifier_wins(),
    )
    .map_err(|e| {
        eprintln!("error: {e}");
        1i32
    })?;
    let diagnose_result = diagnose_result.with_plugin_contributions(contributions);
    let setup = GeneratedSetup::detect(&build, &cwd, &OsFs);
    let config_path = cwd.join("soll.toml");
    let recommendation = generate_toml_recommendation(&diagnose_result);
    let existing = if config_path.is_file() {
        std::fs::read_to_string(&config_path).map_err(|e| {
            eprintln!("error: failed to read {}: {e}", config_path.display());
            1i32
        })?
    } else {
        String::new()
    };
    let toml = merge_into_existing(&existing, &recommendation, &setup).map_err(|e| {
        eprintln!("error: {e}");
        1i32
    })?;
    for note in setup_notes(&toml, &setup, &build.files).map_err(|e| {
        eprintln!("error: {e}");
        1i32
    })? {
        eprintln!("note: {note}");
    }

    if args.write {
        std::fs::write(&config_path, &toml).map_err(|e| {
            eprintln!("error: failed to write {}: {e}", config_path.display());
            1i32
        })?;
        eprintln!("Wrote {}", config_path.display());
    } else {
        print!("{toml}");
    }

    Ok(())
}

/// Runs the `config` sub-command.
///
/// Without a plugin argument, loads `soll.toml` from the current directory,
/// merges CLI flag overrides (`--provision`, `--collector`, `--core-only`),
/// and prints the resulting configuration as a [`CliResponse<ConfigData>`]
/// JSON envelope.
///
/// With `plugin = Some("generated")`:
/// - Without `--write`: lists configured generated sources and their status.
/// - With `--write`: stamps `@soll-generated` headers in dist files with
///   the computed input hash from the transitive import graph. Optionally
///   restricted to a single file via `--file`.
fn run_config(args: ConfigArgs) -> Result<(), i32> {
    let cwd = std::env::current_dir().map_err(|e| {
        eprintln!("error: cannot determine cwd: {e}");
        1i32
    })?;

    // Dispatch based on whether a plugin was specified.
    match args.plugin.as_deref() {
        None => run_config_display(&cwd, &args),
        Some("generated") => run_config_generated(&cwd, &args),
        Some(other) => {
            let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
                code: "UNKNOWN_PLUGIN".to_string(),
                message: format!(
                    "unknown plugin '{other}'. Only 'generated' supports config operations."
                ),
                file: None,
                line: None,
                column: None,
                help: None,
            }]);
            response.print();
            Err(1)
        }
    }
}

/// Displays the active configuration as JSON (the original `config` behavior).
fn run_config_display(cwd: &Path, args: &ConfigArgs) -> Result<(), i32> {
    let base_config = SollConfig::load_or_default(cwd, &OsFs).map_err(invalid_config)?;

    // Check if soll.toml exists on disk.
    let config_file = {
        let path = cwd.join("soll.toml");
        if path.exists() {
            Some(path.display().to_string())
        } else {
            None
        }
    };

    let (config, warnings) = merge_config(
        base_config,
        &args.provisions,
        &args.collector,
        args.core_only,
    )
    .map_err(|e| {
        let response: CliResponse<ConfigData> = CliResponse::err(vec![CliError {
            code: "INVALID_CONFIG".to_string(),
            message: e,
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        response.print();
        1i32
    })?;
    print_config_warnings(warnings);

    let data = ConfigData {
        config_file,
        resolve: ResolveData {
            file_relative: config.resolve.file_relative,
            workspaces: config.resolve.workspaces,
            package_manager: config.resolve.package_manager,
            package_imports: config.resolve.package_imports,
        },
        analysis: AnalysisData {
            barrels: config.analysis.barrels,
            bundler: config.analysis.bundler,
            browser_test: config.analysis.browser_test,
        },
    };

    let response = CliResponse::ok(data, vec![], Timing::default());
    response.print();
    Ok(())
}

/// Loads `GeneratedConfig` from soll.toml by parsing the raw TOML and
/// extracting the `[plugins.generated]` table.
///
/// Returns a default (empty sources) config when soll.toml does not exist
/// or does not contain a `[plugins.generated]` section.
fn load_generated_config(cwd: &Path) -> Result<GeneratedConfig, i32> {
    let config_path = cwd.join("soll.toml");
    let content = match std::fs::read_to_string(&config_path) {
        Ok(c) => c,
        Err(_) => return Ok(GeneratedConfig { files: vec![] }),
    };

    let table: toml::Value = toml::from_str(&content).map_err(|e| {
        let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
            code: "INVALID_CONFIG".to_string(),
            message: format!("failed to parse soll.toml: {e}"),
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        response.print();
        1i32
    })?;

    let generated_table = table.get("plugins").and_then(|p| p.get("generated"));

    match generated_table {
        Some(val) => {
            let config: GeneratedConfig =
                val.clone().try_into().map_err(|e: toml::de::Error| {
                    let response: CliResponse<serde_json::Value> =
                        CliResponse::err(vec![CliError {
                            code: "INVALID_CONFIG".to_string(),
                            message: format!("invalid [plugins.generated] config: {e}"),
                            file: None,
                            line: None,
                            column: None,
                            help: None,
                        }]);
                    response.print();
                    1i32
                })?;
            Ok(config)
        }
        None => Ok(GeneratedConfig { files: vec![] }),
    }
}

/// Handles `soll config generated` with optional `--write` and `--file`.
///
/// Without `--write`: prints a JSON summary of configured generated sources
/// and their current status (stale, fresh, or unstamped).
///
/// With `--write`: builds the import graph, computes input hashes for each
/// configured dist file (or just the `--file` if specified), stamps the
/// `@soll-generated` header, and writes the file back to disk.
fn run_config_generated(cwd: &Path, args: &ConfigArgs) -> Result<(), i32> {
    let generated_config = load_generated_config(cwd)?;

    if generated_config.files.is_empty() {
        let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
            code: "NO_FILES".to_string(),
            message: "no generated files configured in [plugins.generated]".to_string(),
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        response.print();
        return Err(1);
    }

    if !args.write {
        // Read-only mode: show configured sources and their status.
        return run_config_generated_status(cwd, &generated_config, args);
    }

    // Write mode: build graph, compute hashes, stamp files.
    run_config_generated_write(cwd, &generated_config, args)
}

/// Shows the status of configured generated sources without writing anything.
///
/// Builds the import graph to compute current input hashes, then reads each
/// dist file's embedded hash to report stale/fresh/unstamped status.
fn run_config_generated_status(
    cwd: &Path,
    generated_config: &GeneratedConfig,
    args: &ConfigArgs,
) -> Result<(), i32> {
    let base_config = SollConfig::load_or_default(cwd, &OsFs).map_err(invalid_config)?;
    let (config, warnings) = merge_config(
        base_config,
        &args.provisions,
        &args.collector,
        args.core_only,
    )
    .map_err(|e| {
        let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
            code: "INVALID_CONFIG".to_string(),
            message: e,
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        response.print();
        1i32
    })?;
    print_config_warnings(warnings);

    let mut plugin_registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)
        .map_err(invalid_config)?;
    plugin_registry =
        plugin_registry.replace(GeneratedPlugin::new().with_config(generated_config.clone()));

    let git_cache = open_git_cache(cwd, args.no_cache);
    let graph_input = build_graph(
        cwd,
        None,
        None,
        GraphBuildOptions {
            vfs: &OsFs,
            plugin_registry: &plugin_registry,
            registry_override: None,
            git_cache,
            config,
        },
    )
    .map_err(|e| {
        let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
            code: "GRAPH_BUILD_FAILED".to_string(),
            message: e,
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        response.print();
        1i32
    })?;

    let graph = &graph_input.result.graph;
    let interner = &graph_input.result.interner;
    let content_hashes = &graph_input.result.content_hashes;

    // Build content hash lookup keyed by root-relative path.
    let hash_lookup: HashMap<&str, [u8; 8]> = content_hashes
        .iter()
        .map(|(path, hash)| (path.as_str(), *hash))
        .collect();

    // Load lockfile composite hashes for external dependency tracking.
    let lockfile_hashes = load_lockfile_hashes_for_stamp(cwd);
    let file_to_externals = build_file_to_externals_index(graph);
    let config_hash = generated_config.content_hash();

    // Find generated files by matching config patterns against graph nodes.
    let generated_files: Vec<(&str, Option<GeneratedHeaderAnnotation>)> = graph
        .nodes_by_path()
        .filter(|node| generated_config.matches(node.path.as_str()))
        .map(|node| {
            let header: Option<GeneratedHeaderAnnotation> = node.annotations.get(&GENERATED_HEADER);
            (node.path.as_str(), header)
        })
        .collect();

    let mut files_status: Vec<serde_json::Value> = Vec::new();

    for (dist_path_str, header) in &generated_files {
        // Use header sources as extra entrypoints for BFS seeding.
        let header_sources: Vec<String> = header
            .as_ref()
            .map(|h| h.sources.clone())
            .unwrap_or_default();
        let expected_hash = compute_expected_hash_for_dist(
            dist_path_str,
            graph,
            interner,
            &hash_lookup,
            &file_to_externals,
            &lockfile_hashes,
            config_hash,
            &header_sources,
        );

        // Read actual hash from the header annotation.
        let actual_hash = header.as_ref().and_then(|h| h.hash.clone());
        let entrypoints: Vec<String> = header
            .as_ref()
            .map(|h| h.sources.clone())
            .unwrap_or_default();

        let status = match (&expected_hash, &actual_hash) {
            (Some(expected), Some(actual)) if expected == actual => "fresh",
            (Some(_), Some(_)) => "stale",
            (Some(_), None) => "unstamped",
            (None, _) => "unknown",
        };

        files_status.push(serde_json::json!({
            "dist": dist_path_str,
            "entrypoints": entrypoints,
            "status": status,
            "expected_hash": expected_hash,
            "actual_hash": actual_hash,
        }));
    }

    let envelope = serde_json::json!({
        "ok": true,
        "data": {
            "sources": files_status,
        },
        "errors": [],
    });
    print_envelope(envelope);

    if let Some(handle) = graph_input.flush_handle {
        let _ = handle.join();
    }

    Ok(())
}

/// Stamps `@soll-generated` headers in configured dist files.
///
/// Builds the import graph, computes the expected input hash for each dist
/// file's transitive import graph, then reads each dist file from disk,
/// calls [`replace_or_prepend_header`] with the computed hash and entrypoint
/// paths, and writes the result back.
fn run_config_generated_write(
    cwd: &Path,
    generated_config: &GeneratedConfig,
    args: &ConfigArgs,
) -> Result<(), i32> {
    let base_config = SollConfig::load_or_default(cwd, &OsFs).map_err(invalid_config)?;
    let (config, warnings) = merge_config(
        base_config,
        &args.provisions,
        &args.collector,
        args.core_only,
    )
    .map_err(|e| {
        let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
            code: "INVALID_CONFIG".to_string(),
            message: e,
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        response.print();
        1i32
    })?;
    print_config_warnings(warnings);

    let mut plugin_registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)
        .map_err(invalid_config)?;
    plugin_registry =
        plugin_registry.replace(GeneratedPlugin::new().with_config(generated_config.clone()));

    let git_cache = open_git_cache(cwd, args.no_cache);
    let graph_input = build_graph(
        cwd,
        None,
        None,
        GraphBuildOptions {
            vfs: &OsFs,
            plugin_registry: &plugin_registry,
            registry_override: None,
            git_cache,
            config,
        },
    )
    .map_err(|e| {
        let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
            code: "GRAPH_BUILD_FAILED".to_string(),
            message: e,
            file: None,
            line: None,
            column: None,
            help: None,
        }]);
        response.print();
        1i32
    })?;

    let graph = &graph_input.result.graph;
    let interner = &graph_input.result.interner;
    let content_hashes = &graph_input.result.content_hashes;

    // Build content hash lookup keyed by root-relative path.
    let hash_lookup: HashMap<&str, [u8; 8]> = content_hashes
        .iter()
        .map(|(path, hash)| (path.as_str(), *hash))
        .collect();

    // Load lockfile composite hashes for external dependency tracking.
    let lockfile_hashes = load_lockfile_hashes_for_stamp(cwd);
    let file_to_externals = build_file_to_externals_index(graph);
    let config_hash = generated_config.content_hash();

    // Find generated files by matching config patterns against graph nodes.
    // Optionally filter to a single file via --file.
    let generated_files: Vec<(String, Option<GeneratedHeaderAnnotation>)> = graph
        .nodes_by_path()
        .filter(|node| generated_config.matches(node.path.as_str()))
        .filter(|node| {
            if let Some(ref file_filter) = args.file {
                let filter_str = file_filter.to_string_lossy();
                node.path.as_str() == filter_str.as_ref()
                    || file_filter == Path::new(node.path.as_str())
            } else {
                true
            }
        })
        .map(|node| {
            let header: Option<GeneratedHeaderAnnotation> = node.annotations.get(&GENERATED_HEADER);
            (node.path.as_str().to_owned(), header)
        })
        .collect();

    if generated_files.is_empty() {
        if let Some(ref file_filter) = args.file {
            let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
                code: "FILE_NOT_CONFIGURED".to_string(),
                message: format!(
                    "file '{}' is not configured in [plugins.generated].files or not in graph",
                    file_filter.display()
                ),
                file: None,
                line: None,
                column: None,
                help: None,
            }]);
            response.print();
            if let Some(handle) = graph_input.flush_handle {
                let _ = handle.join();
            }
            return Err(1);
        }
    }

    let mut stamped: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut errors: Vec<serde_json::Value> = Vec::new();

    for (dist_path_str, header) in &generated_files {
        // Build the source list for the header. Priority:
        // 1. --source CLI args (if provided)
        // 2. Existing header's @soll-source lines
        // 3. Empty (no sources)
        let source_list: Vec<String> = if !args.sources.is_empty() {
            args.sources.clone()
        } else {
            header
                .as_ref()
                .map(|h| h.sources.clone())
                .unwrap_or_default()
        };

        // Use source_list as extra entrypoints for BFS seeding, since the
        // edge reducer may not have created edges (unstamped file case).
        let expected_hash = compute_expected_hash_for_dist(
            dist_path_str,
            graph,
            interner,
            &hash_lookup,
            &file_to_externals,
            &lockfile_hashes,
            config_hash,
            &source_list,
        );

        let Some(hash) = expected_hash else {
            skipped.push(dist_path_str.clone());
            continue;
        };

        let dist_path = cwd.join(dist_path_str);

        // Detect comment syntax from the file extension.
        let syntax = match CommentSyntax::for_path(&dist_path) {
            Some(s) => s,
            None => {
                errors.push(serde_json::json!({
                    "dist": dist_path_str,
                    "error": format!("unsupported file extension for comment syntax: {}", dist_path_str),
                }));
                continue;
            }
        };

        // Read the dist file from disk.
        let content = match std::fs::read_to_string(&dist_path) {
            Ok(c) => c,
            Err(e) => {
                errors.push(serde_json::json!({
                    "dist": dist_path_str,
                    "error": format!("cannot read {}: {e}", dist_path_str),
                }));
                continue;
            }
        };

        let source_refs: Vec<&str> = source_list.iter().map(String::as_str).collect();

        // Preserve the existing @soll-command from the header, if any.
        let command_str: Option<String> = header.as_ref().and_then(|h| h.command.clone());
        let command_ref = command_str.as_deref();

        // Stamp the file.
        let stamped_content =
            replace_or_prepend_header(&content, &source_refs, &hash, command_ref, &syntax);

        // Write back.
        if let Err(e) = std::fs::write(&dist_path, &stamped_content) {
            errors.push(serde_json::json!({
                "dist": dist_path_str,
                "error": format!("cannot write {}: {e}", dist_path_str),
            }));
            continue;
        }

        stamped.push(dist_path_str.clone());
    }

    let envelope = serde_json::json!({
        "ok": true,
        "data": {
            "stamped": stamped,
            "skipped": skipped,
            "errors": errors,
        },
    });
    print_envelope(envelope);

    if let Some(handle) = graph_input.flush_handle {
        let _ = handle.join();
    }

    Ok(())
}

/// Computes the expected input hash for a single generated dist file.
///
/// BFS-walks from the dist file's node via `graph.imports()` — the graph
/// reducer has already added edges from the dist file to its entrypoints,
/// so the walk reaches all transitive source files. When `extra_entrypoints`
/// is non-empty, those paths are also seeded into the BFS to handle the
/// stamp-before-header case where the edge reducer hasn't yet created edges.
/// Collects content hashes and external dependency composite hashes, then
/// returns the hash string. Returns `None` if the dist file is not in the graph.
// The 8 parameters mirror the calling convention of the previous
// `compute_expected_hash_for_source`; a context struct would require an
// intermediate allocation for what is already an internal helper.
#[allow(clippy::too_many_arguments)]
fn compute_expected_hash_for_dist(
    dist_path: &str,
    graph: &soll_graph::ImportGraph,
    interner: &soll_core::Interner,
    hash_lookup: &HashMap<&str, [u8; 8]>,
    file_to_externals: &HashMap<soll_core::FileId, Vec<String>>,
    lockfile_hashes: &HashMap<String, soll_lockfile::types::PackageCompositeHash>,
    config_hash: u64,
    extra_entrypoints: &[String],
) -> Option<String> {
    // Look up the dist file in the graph.
    let dist_intern_id = interner.lookup(dist_path)?;
    let dist_file_id = soll_core::FileId::new(dist_intern_id);

    // BFS-walk transitive imports from the dist file itself.
    // The graph reducer added edges from dist → entrypoints, so entrypoints
    // and their transitive deps are reachable.
    let mut visited: HashSet<soll_core::FileId> = HashSet::new();
    let mut queue: VecDeque<soll_core::FileId> = VecDeque::new();
    visited.insert(dist_file_id);
    queue.push_back(dist_file_id);

    // Also seed any extra entrypoints into the BFS. This is used by the
    // stamp command to include entrypoints from --source args or existing
    // header sources, since the edge reducer may not have created edges yet.
    for ep in extra_entrypoints {
        if let Some(ep_intern_id) = interner.lookup(ep.as_str()) {
            let ep_file_id = soll_core::FileId::new(ep_intern_id);
            if graph.node(ep_file_id).is_some() && visited.insert(ep_file_id) {
                queue.push_back(ep_file_id);
            }
        }
    }

    while let Some(current) = queue.pop_front() {
        for edge in graph.imports(current) {
            if visited.insert(edge.to) {
                queue.push_back(edge.to);
            }
        }
    }

    // Collect content hashes from the hash lookup for all visited files,
    // excluding the dist file itself (it's the output, not an input).
    let source_files: Vec<(&str, [u8; 8])> = visited
        .iter()
        .filter(|&&fid| fid != dist_file_id)
        .filter_map(|&fid| {
            let node = graph.node(fid)?;
            let path = node.path.as_str();
            let content_hash = hash_lookup.get(path)?;
            Some((path, *content_hash))
        })
        .collect();

    // Collect external dep composite hashes for packages imported by any
    // file in the transitive set.
    let mut seen_packages: HashSet<&str> = HashSet::new();
    let external_deps: Vec<(&str, [u8; 32])> = visited
        .iter()
        .filter(|&&fid| fid != dist_file_id)
        .flat_map(|fid| {
            file_to_externals
                .get(fid)
                .map(|v| v.as_slice())
                .unwrap_or(&[])
        })
        .filter(|pkg_name| seen_packages.insert(pkg_name.as_str()))
        .filter_map(|pkg_name| {
            lockfile_hashes
                .get(pkg_name.as_str())
                .map(|h| (pkg_name.as_str(), h.0))
        })
        .collect();

    Some(compute_input_hash(
        &source_files,
        &external_deps,
        config_hash,
    ))
}

/// Builds a mapping from `FileId` to the external packages it imports.
///
/// Inverts the `external_imported_by` index on the graph so the stamping
/// logic can look up which packages a given source file depends on.
fn build_file_to_externals_index(
    graph: &soll_graph::ImportGraph,
) -> HashMap<soll_core::FileId, Vec<String>> {
    let mut map: HashMap<soll_core::FileId, Vec<String>> = HashMap::new();
    for (pkg_name, file_ids) in graph.external_imported_by_iter() {
        for &file_id in file_ids {
            map.entry(file_id).or_default().push(pkg_name.to_string());
        }
    }
    map
}

/// Probes the workspace root for known lockfile names and computes composite
/// hashes for all packages found.
///
/// Returns an empty map if no lockfile is found or if parsing fails. This
/// mirrors the lockfile probing in the `GeneratedFileReducer` so the stamp
/// command computes the same hash.
fn load_lockfile_hashes_for_stamp(
    root: &Path,
) -> HashMap<String, soll_lockfile::types::PackageCompositeHash> {
    const LOCKFILE_NAMES: &[&str] = &[
        "pnpm-lock.yaml",
        "package-lock.json",
        "yarn.lock",
        "bun.lock",
    ];

    for &name in LOCKFILE_NAMES {
        let lockfile_path = root.join(name);
        if !lockfile_path.is_file() {
            continue;
        }
        let content = match std::fs::read_to_string(&lockfile_path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let parser = match soll_lockfile::parser::parser_for_path(&lockfile_path) {
            Some(p) => p,
            None => continue,
        };
        let lockfile = match parser.parse(&content) {
            Ok(lf) => lf,
            Err(_) => continue,
        };
        return compute_composite_hashes(&lockfile);
    }
    HashMap::new()
}

fn print_envelope(envelope: serde_json::Value) {
    println!("{}", soll_core::json::to_string(&envelope).unwrap());
}

/// Maps a [`GraphTiming`] and an `affected_ms` value to the output [`Timing`] struct.
///
/// Converts per-reducer `Vec<(String, u64)>` tuples into [`ReducerGroupTiming`]
/// values with aggregated `total_ms` and individual `items`. Called by both
/// `run_affected` (with a real `affected_ms`) and `run_inspect` (with `0`).
fn timing_to_output(gt: &GraphTiming, affected_ms: u64) -> Timing {
    let spec_reducers = reducer_group(&gt.build.pipeline.specifier_reducers);
    let graph_reducers = reducer_group(&gt.build.pipeline.graph_reducers);
    let enrichment_reducers = reducer_group(&gt.build.pipeline.enrichment_reducers);
    let fact_collectors = reducer_group(&gt.build.fact_collectors);

    let parse_profile = ParseProfile {
        file_count: gt.parse_timing.file_count,
        p50_us: gt.parse_timing.p50_us,
        p95_us: gt.parse_timing.p95_us,
        outliers: gt
            .parse_timing
            .outliers
            .iter()
            .map(|o| FileTimingEntry {
                path: o.path.clone(),
                duration_us: o.duration_us,
            })
            .collect(),
    };

    let facts_cache = if gt.cache_tier1_hits > 0 || gt.cache_tier2_hits > 0 || gt.cache_misses > 0 {
        let total = gt.cache_tier1_hits + gt.cache_tier2_hits + gt.cache_misses;
        let hit_rate = if total > 0 {
            (gt.cache_tier1_hits + gt.cache_tier2_hits) as f64 / total as f64
        } else {
            0.0
        };
        Some(FactsCacheTiming {
            tier1_hits: gt.cache_tier1_hits,
            tier2_hits: gt.cache_tier2_hits,
            misses: gt.cache_misses,
            hit_rate,
            read_us: gt.cache_read_us,
            write_us: gt.cache_write_us,
        })
    } else {
        None
    };

    Timing {
        total_ms: gt.total_ms,
        listing_ms: gt.listing_ms,
        diff_ms: gt.diff_ms,
        topology_ms: gt.topology_ms,
        facts_ms: gt.build.facts_ms,
        facts_parallel_ms: gt.build.facts_parallel_ms,
        facts_merge_ms: gt.build.facts_merge_ms,
        base_graph_ms: gt.build.base_graph_ms,
        phases: PhaseTiming {
            build_setup_us: gt.setup_us,
            build_exit_us: gt.exit_us,
            build: gt.phases,
            ..PhaseTiming::default()
        },
        specifier_reducers: spec_reducers,
        graph_reducers,
        enrichment_reducers,
        fact_collectors,
        affected_ms,
        parse_profile,
        facts_cache,
        overlay_fallback: None,
    }
}

/// Converts a `Vec<(name, ms)>` slice into a [`ReducerGroupTiming`].
///
/// Sums `ms` values to produce `total_ms`; preserves insertion order in `items`.
fn reducer_group(items: &[(String, u64)]) -> ReducerGroupTiming {
    let total_ms = items.iter().map(|(_, ms)| ms).sum();
    ReducerGroupTiming {
        total_ms,
        items: items
            .iter()
            .map(|(name, ms)| ReducerTiming {
                name: name.clone(),
                ms: *ms,
            })
            .collect(),
    }
}

/// Merges CLI flags into a [`SollConfig`].
///
/// Applies `--provision` flags (enabling named provisions), `--collector` flags
/// (validating names), and `--core-only` (overriding to [`SollConfig::core_only`]).
/// Returns `Err(String)` for unknown provision or collector names. Returns the
/// warnings of the load and of the provisions with the config.
fn merge_config(
    (mut config, mut warnings): (SollConfig, Vec<ConfigWarning>),
    provisions: &[String],
    collectors: &[String],
    core_only: bool,
) -> Result<(SollConfig, Vec<ConfigWarning>), String> {
    // Validate collector names early (before core_only override).
    for name in collectors {
        if !KNOWN_COLLECTORS.contains(&name.as_str()) {
            return Err(format!(
                "unknown collector '{}'. Valid collectors: {}",
                name,
                KNOWN_COLLECTORS.join(", ")
            ));
        }
    }

    if core_only {
        return Ok((SollConfig::core_only(), warnings));
    }

    // Apply --provision flags.
    for name in provisions {
        warnings.extend(config.enable_provision(name)?);
    }

    Ok((config, warnings))
}

/// Prints each distinct warning once on stderr.
fn print_config_warnings(warnings: Vec<ConfigWarning>) {
    let mut printed: Vec<ConfigWarning> = Vec::new();
    for warning in warnings {
        if !printed.contains(&warning) {
            eprintln!("{warning}");
            printed.push(warning);
        }
    }
}

/// Builds a [`FactCollectorRegistry`] from the value of the `--collectors` CLI flag.
///
/// Parses a comma-separated list of collector names. Recognised values:
/// - `all` — registers all four built-in collectors.
/// - `none` — returns an empty registry (same as omitting the flag).
/// - `jest-mock` — registers [`JestMockCollector`].
/// - `dynamic-require` — registers [`DynamicRequireCollector`].
/// - `react-lazy` — registers [`ReactLazyCollector`].
///
/// Unknown names are silently ignored. When `flag` is `None`, returns `None`
/// so the caller uses the pipeline default (all built-in collectors). When
/// `"none"`, returns an empty registry to disable all collectors.
fn build_registry_from_flag(flag: Option<&str>) -> Option<FactCollectorRegistry> {
    let value = flag?;

    let names: Vec<&str> = value.split(',').map(str::trim).collect();

    if names.contains(&"all") {
        return Some(FactCollectorRegistry::new().with_defaults());
    }

    let mut registry = FactCollectorRegistry::new();
    for name in names {
        registry = match name {
            "jest-mock" => registry.add(JestMockCollector::new()),
            "dynamic-require" => registry.add(DynamicRequireCollector::new()),
            "react-lazy" => registry.add(ReactLazyCollector::new()),
            "none" | "" => registry,
            _ => registry,
        };
    }
    Some(registry)
}

fn root_relative_paths(changed: &[PathBuf], root: &Path, cwd: &Path) -> Vec<PathBuf> {
    changed
        .iter()
        .filter_map(|p| {
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            };
            soll_core::path::RootRelativePath::from_absolute(&abs, root)
                .map(|rel| PathBuf::from(rel.as_str()))
        })
        .collect()
}

/// Resolves the set of changed external packages by auto-detecting
/// dependency-manifest changes among the root-relative `changed` paths.
///
/// Any changed path that classifies as a precisely-diffable lockfile
/// ([`soll_lockfile::manifest`]) is diffed against its base pre-image
/// (from `base`, defaulting to `HEAD`) with no explicit lockfile flag needed —
/// this is what closes F-1 for the default `soll affected --changed
/// <lockfile>` / `--base <ref>` invocations. Manifests that cannot be
/// diffed precisely are returned as [`Deopt`](soll_lockfile::manifest::Deopt)
/// records instead.
///
/// Config (`[affected] manifest-deopt` in `soll.toml`) is the sole
/// enable/disable mechanism for this behavior — there is no CLI flag.
/// When `manifest_deopt_enabled` is `false`, returns empty results
/// unconditionally (opting fully out of F-1 handling).
fn resolve_changed_packages(
    changed: &[PathBuf],
    base: Option<&str>,
    manifest_deopt_enabled: bool,
    root: &Path,
) -> (HashSet<String>, Vec<soll_lockfile::manifest::Deopt>) {
    let mut changed_packages = HashSet::new();
    let mut deopts: Vec<soll_lockfile::manifest::Deopt> = Vec::new();

    if manifest_deopt_enabled && !changed.is_empty() {
        let read_base = |p: &Path| base_text(base, root, &p.to_string_lossy());
        let read_current = |p: &Path| {
            // The input `p` is root-relative; join with root to read from disk.
            std::fs::read_to_string(root.join(p)).ok()
        };
        let resolution =
            soll_lockfile::manifest::resolve_manifest_changes(changed, &read_base, &read_current);
        changed_packages.extend(resolution.changed_packages);
        deopts.extend(resolution.deopts);
    }

    (changed_packages, deopts)
}

/// Reads the text of a root-relative file before the change, like the manifest rule of F-1.
/// Without `--base`, it reads HEAD. When HEAD has the text on disk, the change is committed,
/// so it reads the parent of HEAD.
fn base_text(base: Option<&str>, root: &Path, rel_path: &str) -> Option<String> {
    let base_ref = base.unwrap_or("HEAD");
    let base_explicit = base.is_some();
    let candidate = git_show_base(base_ref, rel_path);
    if !base_explicit {
        if let Some(ref current) = candidate {
            let disk_path = root.join(rel_path);
            if std::fs::read_to_string(&disk_path).ok().as_ref() == Some(current) {
                if let Some(parent) = git_show_base(&format!("{base_ref}~1"), rel_path) {
                    return Some(parent);
                }
            }
        }
    }
    candidate
}

/// Marks each changed manifest that can declare `pytest11` entry points in its old or new text.
/// It reads the old text like the manifest rule, so a removed `pytest11` group also counts.
fn mark_entry_point_manifests(
    build_result: &mut soll_graph::GraphBuildResult,
    changed: &[PathBuf],
    base: Option<&str>,
    root: &Path,
    cwd: &Path,
) {
    let changed_paths: Vec<String> = changed
        .iter()
        .filter_map(|path| {
            let absolute = if path.is_absolute() {
                path.clone()
            } else {
                cwd.join(path)
            };
            soll_core::path::RootRelativePath::from_absolute(&absolute, root)
                .map(|relative| relative.as_str().to_string())
        })
        .collect();
    mark_changed_entry_point_manifests(
        &mut build_result.graph,
        &build_result.interner,
        &changed_paths,
        &|path| base_text(base, root, path),
        &|path| {
            std::fs::read(root.join(path))
                .ok()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        },
    );
}

/// Reads the old (base-ref) version of a file from git.
///
/// Uses `git show <base>:<path>` to retrieve the file content at the given
/// base ref. Returns `None` if git fails (e.g., the file is new and has no
/// base version).
fn git_show_base(base: &str, rel_path: &str) -> Option<String> {
    let output = process::Command::new("git")
        .args(["show", &format!("{base}:{rel_path}")])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    String::from_utf8(output.stdout).ok()
}

/// Computes affected job keys for a workflow file in the affected set.
///
/// Returns `None` if the file is not a workflow or has no job annotations.
/// Returns `Some(sorted_job_keys)` with the fully expanded affected jobs,
/// combining three sources:
///
/// 1. **Structural diff** — if the workflow itself is directly changed, diffs
///    `gha.job_hashes` between the base and current version to find modified jobs.
/// 2. **Dependency change** — checks which of the workflow's imports are in the
///    affected set and maps them to jobs via `gha.job_uses`.
/// 3. **Needs expansion** — transitively expands through `gha.needs_graph` so
///    that downstream jobs are included when their upstream dependencies change.
fn compute_affected_jobs(
    file_id: soll_core::FileId,
    graph: &soll_graph::ImportGraph,
    affected: &AffectedSet,
    changed_ids: &[soll_core::FileId],
    base_ref: Option<&str>,
    root: &std::path::Path,
) -> Option<Vec<String>> {
    let node = graph.node(file_id)?;

    // Only process files with gha.job_hashes (workflow files).
    let job_hashes: HashMap<String, Vec<u8>> =
        node.annotations.get(&soll_core::gha::GHA_JOB_HASHES)?;
    let needs_graph: HashMap<String, Vec<String>> = node
        .annotations
        .get(&soll_core::gha::GHA_NEEDS_GRAPH)
        .unwrap_or_default();
    let job_uses: HashMap<String, Vec<String>> = node
        .annotations
        .get(&soll_core::gha::GHA_JOB_USES)
        .unwrap_or_default();

    let mut changed_jobs: HashSet<String> = HashSet::new();

    // 1. If workflow itself is directly changed, diff job hashes.
    if changed_ids.contains(&file_id) {
        let rel_path = node.path.as_str();
        match base_ref.and_then(|base| git_show_base(base, rel_path)) {
            Some(old_content) => {
                let new_content = std::fs::read_to_string(root.join(rel_path)).ok();
                if let Some(new) = new_content {
                    let diff = soll_parser::gha_diff::diff_workflow_jobs(&old_content, &new);
                    changed_jobs.extend(diff);
                } else {
                    // Can't read new content — all jobs affected.
                    changed_jobs.extend(job_hashes.keys().cloned());
                }
            }
            None => {
                // No base version — all jobs changed.
                changed_jobs.extend(job_hashes.keys().cloned());
            }
        }
    }

    // 2. Check which imports of the workflow are affected.
    for edge in graph.imports(file_id) {
        if affected.is_affected(edge.to) {
            // Find which jobs use this import.
            let import_path = graph.node(edge.to).map(|n| n.path.as_str()).unwrap_or("");
            for (job_key, uses) in &job_uses {
                if uses.iter().any(|u| u == import_path) {
                    changed_jobs.insert(job_key.clone());
                }
            }
        }
    }

    // 3. Expand through needs graph (reverse: if job A needs B, and B changed, A is affected).
    let expanded = expand_through_needs(&changed_jobs, &needs_graph);

    let mut result: Vec<String> = expanded.into_iter().collect();
    result.sort();
    Some(result)
}

/// Expands a set of changed jobs through the needs graph.
///
/// If job A needs B, and B is in the changed set, then A is also affected.
/// Iterates until no new jobs are added (fixed-point expansion).
fn expand_through_needs(
    changed: &HashSet<String>,
    needs_graph: &HashMap<String, Vec<String>>,
) -> HashSet<String> {
    let mut result = changed.clone();
    let mut changed_something = true;
    while changed_something {
        changed_something = false;
        for (job, needs) in needs_graph {
            if !result.contains(job) && needs.iter().any(|n| result.contains(n)) {
                result.insert(job.clone());
                changed_something = true;
            }
        }
    }
    result
}

/// Extracts annotations from a graph node as a JSON-friendly map.
///
/// Delegates to [`soll_cli_inspect::annotate::extract_annotations`] which
/// deserializes postcard-encoded values as common types and converts to JSON.
fn annotations_for_file(
    file_id: soll_core::FileId,
    graph: &soll_graph::ImportGraph,
) -> HashMap<String, serde_json::Value> {
    let Some(node) = graph.node(file_id) else {
        return HashMap::new();
    };
    soll_cli_inspect::annotate::extract_annotations(
        &node.annotations,
        &soll_cli_inspect::output::DisplayFilter::All,
    )
}

/// Opens the git-aware cache for the repository at `root`.
///
/// The cache lives inside `.git/soll/` (shared across worktrees) and
/// provides content-addressed blob storage and per-commit manifests.
/// Returns `None` when `no_cache` is set, so the build neither reads nor
/// writes the cache. Also returns `None` if `root` is not inside a git
/// repository or if any underlying store fails to initialize.
fn open_git_cache(root: &std::path::Path, no_cache: bool) -> Option<Arc<GitCache>> {
    if no_cache {
        return None;
    }
    GitCache::open(root).map(Arc::new)
}

fn invalid_config(message: String) -> i32 {
    let response: CliResponse<serde_json::Value> = CliResponse::err(vec![CliError {
        code: "INVALID_CONFIG".to_string(),
        message,
        file: None,
        line: None,
        column: None,
        help: None,
    }]);
    response.print();
    1
}
