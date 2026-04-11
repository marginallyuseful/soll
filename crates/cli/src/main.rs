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
use std::sync::Arc;
use std::time::Instant;

use clap::{Args, Parser, Subcommand};

use filescope_cli::affected::{AffectedData, AffectedFiles};
use filescope_cli::diagnose::{generate_toml_recommendation, DiagnoseResult};
use filescope_cli::explain::explain_affected;
use filescope_cli::graph_builder::{
    build_graph, build_graph_with_mode, GraphBuildOptions, GraphTiming,
};
use filescope_cli::inspect::{inspect_file, InspectData};
use filescope_cli::output::{
    AnalysisData, CliError, CliResponse, ConfigData, FactsCacheTiming, FileTimingEntry,
    ParseProfile, ReducerGroupTiming, ReducerTiming, ResolveData, Timing,
};
use filescope_core::config::{FilescopeConfig, KNOWN_COLLECTORS};
use filescope_core::vfs::OsFs;
use filescope_facts::custom::dynamic_require::DynamicRequireCollector;
use filescope_facts::custom::jest_mock::JestMockCollector;
use filescope_facts::custom::react_lazy::ReactLazyCollector;
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_graph::affected::AffectedSet;
use filescope_store::flat_file::FlatFileCache;
use filescope_store::types::CACHE_SCHEMA_VERSION;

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
    /// Show the active configuration after merging filescope.toml with CLI overrides.
    Config(ConfigArgs),
    /// Auto-detect required provisions and recommend a filescope.toml.
    Diagnose(DiagnoseArgs),
}

/// Arguments for the `diagnose` sub-command.
#[derive(Args, Debug)]
struct DiagnoseArgs {
    /// Write the recommended config to filescope.toml instead of printing to stdout.
    #[arg(long)]
    write: bool,
}

/// Arguments for the `config` sub-command.
#[derive(Args, Debug)]
struct ConfigArgs {
    /// Enable a provision by name (repeatable).
    #[arg(long = "provision")]
    provisions: Vec<String>,

    /// Enable a fact collector by name (repeatable).
    #[arg(long = "collector")]
    collector: Vec<String>,

    /// Disable all provisions and collectors (pure core pipeline).
    #[arg(long)]
    core_only: bool,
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

    /// Include untracked files even when --base is provided.
    ///
    /// By default, when `--base` is specified, only git-tracked files are
    /// discovered (skipping the ~1s untracked-file walk). Use this flag
    /// to force full file discovery including untracked files.
    #[arg(long)]
    include_untracked: bool,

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

    /// Include debug-level diagnostics (barrel warnings, etc.) in the errors array.
    ///
    /// By default, informational warnings are hidden from the output.
    /// Pass `--debug` to include them.
    #[arg(long)]
    debug: bool,

    /// Disable the on-disk facts cache. Every file will be parsed fresh.
    #[arg(long)]
    no_cache: bool,

    /// Enable a provision by name (repeatable). Provisions extend core resolution.
    ///
    /// Valid names: file-relative, tsconfig-paths, workspaces, package-manager, barrels.
    /// Enables the named provision on top of the loaded filescope.toml config.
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
    /// Overrides filescope.toml and any --provision / --collector flags.
    /// The resulting pipeline uses only ExactMatchReducer with no collectors.
    #[arg(long)]
    core_only: bool,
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

    /// Include debug-level diagnostics (barrel warnings, etc.) in the errors array.
    #[arg(long)]
    debug: bool,

    /// Disable the on-disk facts cache. Every file will be parsed fresh.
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

    /// Include untracked files even when --base is provided.
    #[arg(long)]
    include_untracked: bool,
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
                    process::exit(0);
                }
            }
        }
        Command::Inspect(args) => {
            if let Err(exit_code) = run_inspect(args) {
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
    }
}

/// Runs the `affected` sub-command and returns an exit code.
///
/// Returns `Ok(0)` on success (even when the affected set is empty).
/// Returns `Ok(1)` when `--strict` is set and soft errors are present.
/// Returns `Err(msg)` on a hard failure that prevented graph construction.
fn run_affected(args: AffectedArgs) -> Result<i32, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("cannot determine cwd: {e}"))?;
    let changed_packages = resolve_changed_packages(&args)?;

    // Determine files_override from --files flag.
    let files_override = if args.files.is_empty() {
        None
    } else {
        Some(args.files.clone())
    };

    // Build a fact collector registry from the --collectors flag.
    let registry = build_registry_from_flag(args.collectors.as_deref());

    // Open the on-disk facts cache unless --no-cache was passed.
    let cache: Option<Arc<dyn filescope_store::traits::FactsCache>> = if args.no_cache {
        None
    } else {
        open_facts_cache(&cwd, &registry)
    };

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
    let mode = if (args.base.is_some() || !args.changed.is_empty()) && !args.include_untracked {
        filescope_discovery::types::DiscoveryMode::GitTracked
    } else {
        filescope_discovery::types::DiscoveryMode::Auto
    };
    let base_config = FilescopeConfig::load_or_default(&cwd, &OsFs);
    let config = merge_config(
        base_config,
        &args.provisions,
        &args.collector,
        args.core_only,
    )?;
    let graph_input = build_graph_with_mode(
        &cwd,
        files_override,
        base_ref,
        mode,
        GraphBuildOptions {
            vfs: &OsFs,
            registry,
            cache,
            config,
        },
    )?;

    let flush_handle = graph_input.flush_handle;
    let snapshot = graph_input.snapshot;
    let build_result = graph_input.result;
    let graph = &build_result.graph;
    let interner = &build_result.interner;
    let timing = graph_input.timing;

    // Determine the changed files (seed set for affected-set BFS).
    let changed_file_paths: Vec<PathBuf> = if !args.changed.is_empty() {
        args.changed.clone()
    } else {
        snapshot.changed_files.clone().unwrap_or_default()
    };

    // Collect soft errors from the graph build diagnostics.
    let mut errors: Vec<CliError> = build_result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|d| args.debug || !d.is_warning())
        .map(|d| CliError {
            code: "DIAGNOSTIC".to_string(),
            message: d.message.clone(),
            file: d.file.clone(),
            line: d.location.map(|l| l.line),
            column: d.location.map(|l| l.column),
            help: None,
        })
        .collect();

    // Resolve changed file paths to FileIds via the interner.
    // FileIds are interned with root-relative paths, so we must convert
    // each changed file to a root-relative path before looking it up.
    let mut changed_ids: Vec<filescope_core::FileId> = Vec::new();
    for path in &changed_file_paths {
        let abs = if path.is_absolute() {
            path.clone()
        } else {
            cwd.join(path)
        };
        match filescope_core::path::RootRelativePath::from_absolute(&abs, &graph_input.root) {
            Some(rel) => match interner.lookup(rel.as_str()) {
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

    // Compute the affected set from changed files and changed packages — time it.
    let affected_start = Instant::now();
    let affected = AffectedSet::compute_with_deps(&changed_ids, &changed_packages, graph);
    let affected_ms = affected_start.elapsed().as_millis() as u64;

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
            .map(|node| node.path.as_str().to_owned())
            .collect();
        paths.sort();
        AffectedFiles::Simple(paths)
    };

    let changed_file_strings: Vec<String> = changed_file_paths
        .iter()
        .map(|p| p.display().to_string())
        .collect();

    let changed_package_strings: Vec<String> = changed_packages.iter().cloned().collect();

    let data = AffectedData {
        files,
        changed_files: changed_file_strings,
        changed_packages: changed_package_strings,
        node_count: graph.node_count(),
        edge_count: graph.edge_count(),
    };

    let has_errors = !errors.is_empty();

    let response = CliResponse::ok(data, errors, timing_to_output(&timing, affected_ms));
    response.print();

    // Wait for the background cache flush to finish before the process exits.
    if let Some(handle) = flush_handle {
        let _ = handle.join();
    }

    if args.strict && has_errors {
        Ok(1)
    } else {
        Ok(0)
    }
}

/// Runs the `inspect` sub-command.
///
/// Builds the full import graph via [`build_graph`] with auto-discovery,
/// looks up the target file via [`inspect_file`], and prints a
/// [`CliResponse<InspectData>`] JSON envelope containing forward and reverse
/// edges. Returns `Err(1)` on `FILE_NOT_FOUND` or when `--strict` is set and
/// errors are non-empty.
fn run_inspect(args: InspectArgs) -> Result<(), i32> {
    let cwd = std::env::current_dir().map_err(|e| {
        eprintln!("error: cannot determine cwd: {e}");
        1i32
    })?;

    // Build a fact collector registry from the --collectors flag.
    let registry = build_registry_from_flag(args.collectors.as_deref());

    // Open the on-disk facts cache unless --no-cache was passed.
    let cache: Option<Arc<dyn filescope_store::traits::FactsCache>> = if args.no_cache {
        None
    } else {
        open_facts_cache(&cwd, &registry)
    };

    // Load config from filescope.toml (or default if missing), then merge CLI flags.
    let base_config = FilescopeConfig::load_or_default(&cwd, &OsFs);
    let config = merge_config(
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
        response.print();
        1i32
    })?;

    // Build the full graph using auto-discovery (no files_override, no base_ref).
    let graph_input = build_graph(
        &cwd,
        None,
        None,
        GraphBuildOptions {
            vfs: &OsFs,
            registry,
            cache,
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
        response.print();
        1i32
    })?;

    let flush_handle_inspect = graph_input.flush_handle;
    let file_str = args.file.to_string_lossy();
    let (data, mut errors) = inspect_file(&file_str, &cwd, &graph_input.result);

    // Include build diagnostics (parse-skipped warnings, etc.) in the output.
    for d in graph_input.result.diagnostics.diagnostics() {
        if args.debug || !d.is_warning() {
            errors.push(CliError {
                code: "DIAGNOSTIC".to_string(),
                message: d.message.clone(),
                file: d.file.clone(),
                line: None,
                column: None,
                help: None,
            });
        }
    }

    let has_errors = !errors.is_empty();
    let ok = data.is_some();

    // Inspect has no affected-set computation, so affected_ms is 0.
    let timing = timing_to_output(&graph_input.timing, 0);

    if ok {
        CliResponse::ok(data, errors, timing).print();
    } else {
        CliResponse::<InspectData>::err(errors).print();
        return Err(1);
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

/// Runs the `diagnose` sub-command.
///
/// Builds the import graph with all provisions and collectors enabled,
/// using [`Pipeline::execute_with_attribution`] to track which reducers
/// resolved specifiers. Generates a recommended `filescope.toml` based
/// on what the project actually needs.
fn run_diagnose(args: DiagnoseArgs) -> Result<(), i32> {
    let cwd = std::env::current_dir().map_err(|e| {
        eprintln!("error: cannot determine cwd: {e}");
        1i32
    })?;

    // Build with all provisions to detect what the project needs.
    let config = FilescopeConfig::all_provisions();

    // Use all collectors for full detection.
    let registry = FactCollectorRegistry::new().with_defaults();

    // Use the facts cache for parse avoidance — parsed imports are identical
    // whether cached or fresh, so attribution is unaffected. The resolution
    // and graph caches are intentionally skipped so every reducer runs.
    let cache = open_facts_cache(&cwd, &registry);

    // Build using the graph_builder helper to get discovery + topology,
    // but use build_with_attribution via the facts pipeline directly.
    use filescope_cli::graph_builder::build_graph_for_diagnose;
    let (result, attribution) = build_graph_for_diagnose(&cwd, &OsFs, registry, config, cache)
        .map_err(|e| {
            eprintln!("error: {e}");
            1i32
        })?;

    let diagnose_result = DiagnoseResult::from_attribution(&attribution, &result.graph);
    let toml = generate_toml_recommendation(&diagnose_result);

    if args.write {
        let config_path = cwd.join("filescope.toml");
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
/// Loads `filescope.toml` from the current directory, merges CLI flag
/// overrides (`--provision`, `--collector`, `--core-only`), and prints
/// the resulting configuration as a [`CliResponse<ConfigData>`] JSON envelope.
fn run_config(args: ConfigArgs) -> Result<(), i32> {
    let cwd = std::env::current_dir().map_err(|e| {
        eprintln!("error: cannot determine cwd: {e}");
        1i32
    })?;

    let base_config = FilescopeConfig::load_or_default(&cwd, &OsFs);

    // Check if filescope.toml exists on disk.
    let config_file = {
        let path = cwd.join("filescope.toml");
        if path.exists() {
            Some(path.display().to_string())
        } else {
            None
        }
    };

    let config = merge_config(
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

    let data = ConfigData {
        config_file,
        resolve: ResolveData {
            file_relative: config.resolve.file_relative,
            tsconfig_paths: config.resolve.tsconfig_paths,
            workspaces: config.resolve.workspaces,
            package_manager: config.resolve.package_manager,
        },
        analysis: AnalysisData {
            barrels: config.analysis.barrels,
        },
    };

    let response = CliResponse::ok(data, vec![], Timing::default());
    response.print();
    Ok(())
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
        specifier_reducers: spec_reducers,
        graph_reducers,
        enrichment_reducers,
        fact_collectors,
        affected_ms,
        parse_profile,
        facts_cache,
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

/// Merges CLI flags into a [`FilescopeConfig`].
///
/// Applies `--provision` flags (enabling named provisions), `--collector` flags
/// (validating names), and `--core-only` (overriding to [`FilescopeConfig::core_only`]).
/// Returns `Err(String)` for unknown provision or collector names.
fn merge_config(
    mut config: FilescopeConfig,
    provisions: &[String],
    collectors: &[String],
    core_only: bool,
) -> Result<FilescopeConfig, String> {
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
        return Ok(FilescopeConfig::core_only());
    }

    // Apply --provision flags.
    for name in provisions {
        config.enable_provision(name)?;
    }

    Ok(config)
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
/// Unknown names are silently ignored. When `flag` is `None` or `"none"`,
/// returns an empty registry so no collectors run.
fn build_registry_from_flag(flag: Option<&str>) -> FactCollectorRegistry {
    let Some(value) = flag else {
        return FactCollectorRegistry::new();
    };

    let names: Vec<&str> = value.split(',').map(str::trim).collect();

    if names.contains(&"all") {
        return FactCollectorRegistry::new().with_defaults();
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
    registry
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

/// Opens the on-disk facts cache at `<root>/.filescope/cache.bin`.
///
/// Computes a schema version string from the numeric [`CACHE_SCHEMA_VERSION`]
/// and the sorted list of active collector names, so the cache is automatically
/// invalidated when the collector set changes. Returns `None` and logs to stderr
/// on any open error (graceful degradation).
fn open_facts_cache(
    root: &std::path::Path,
    registry: &FactCollectorRegistry,
) -> Option<Arc<dyn filescope_store::traits::FactsCache>> {
    let mut collector_names: Vec<&str> = registry.collectors().iter().map(|c| c.name()).collect();
    collector_names.sort();
    let schema_version = format!("{}:{}", CACHE_SCHEMA_VERSION, collector_names.join(","));
    let cache_path = root.join(".filescope").join("cache.bin");
    match FlatFileCache::open(&cache_path, &schema_version) {
        Ok(c) => Some(Arc::new(c)),
        Err(e) => {
            eprintln!("warning: failed to open facts cache: {e}");
            None
        }
    }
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
