//! `cargo nextest-soll` — soll-aware test runner for Rust projects.
//!
//! Wraps `cargo nextest run` with soll's import-graph-aware change detection.
//! Builds the import graph, computes the affected set from changed files,
//! reads `rust.nextest_filter` annotations from affected graph nodes, and
//! execs `cargo nextest run -E "<filter>"` with the composed filter expression.
//!
//! Follows the soll adapter model: discover changes, build graph, map to
//! runner-specific selection, feed to runner. Fails open — if any step fails,
//! falls back to running the full test suite.
//!
//! # Usage
//!
//! ```text
//! # Local — tests affected by uncommitted changes
//! cargo nextest-soll
//!
//! # CI — tests affected since base ref
//! cargo nextest-soll --base HEAD~1
//!
//! # Pass-through nextest args
//! cargo nextest-soll --base HEAD~1 -- --no-fail-fast --retries 2
//! ```

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use clap::Parser;

use nextest_soll::{
    compose_nextest_filter, extract_package_name, filter_packages, user_chose_packages,
    FilterFragment, RunDecision,
};
use soll_cli::base_blob::BaseReadErrors;
use soll_cli::graph_builder::{build_graph_with_overlay, GraphBuildOptions, RestoreRequest};
use soll_cli::manifest_changes::resolve_changed_packages;
use soll_core::config::SollConfig;
use soll_core::vfs::OsFs;
use soll_core::FileId;
use soll_discovery::cargo::{
    cargo_default_member_packages, cargo_filter_member_names, cargo_member_dirs,
    cargo_root_has_workspace,
};
use soll_facts::custom::rust_test::RUST_OVERSIZED;
use soll_facts::extract::{MAX_RUST_SYNTAX_DEPTH, MAX_TYPESCRIPT_PARSE_SIZE};
use soll_graph::affected::{AffectedSet, SelectionTask};
use soll_graph::directory_dependents::DirectoryDependents;
use soll_graph::dirty_overlay::OverlayPolicy;
use soll_graph::reducer::builtins::rust_test_filter::NEXTEST_FILTER;
use soll_graph::ImportGraph;
use soll_plugin::registry::PluginRegistry;

/// Result of the soll pipeline: run decision and statistics.
struct FilterResult {
    /// Whether to run selectively or skip nextest entirely.
    decision: RunDecision,
    /// Number of graph nodes with nextest_filter annotations (total test targets).
    total_test_targets: usize,
    /// Number of test targets included in the filter (affected).
    affected_test_targets: usize,
    /// Warnings for affected Rust source files that soll did not parse.
    oversized_warnings: Vec<String>,
}

enum FilterError {
    Config(String),
    Other(String),
}

impl From<String> for FilterError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

/// Cargo subcommand that runs nextest scoped to soll-affected tests.
///
/// When invoked as `cargo nextest-soll`, cargo passes `"nextest-soll"` as the
/// first positional argument. The `_subcommand` field absorbs this silently.
/// All arguments after `--` are forwarded to `cargo nextest run`.
#[derive(Parser)]
#[command(name = "cargo-nextest-soll")]
struct Args {
    /// Absorbed subcommand name injected by cargo when invoked as `cargo nextest-soll`.
    #[arg(hide = true, default_value = "nextest-soll")]
    _subcommand: String,

    /// Git ref to diff against (CI mode). Without this, uses uncommitted changes.
    #[arg(long)]
    base: Option<String>,

    /// Explicit changed file list (overrides git detection).
    #[arg(long)]
    changed: Vec<String>,

    /// Exclude package from test run (repeatable).
    #[arg(long)]
    exclude: Vec<String>,

    /// Arguments to pass through to `cargo nextest run`.
    #[arg(last = true)]
    nextest_args: Vec<String>,
}

fn main() {
    let args = Args::parse();

    // Attempt the full soll pipeline. On any failure, fall back to running
    // the full suite — never break the test run because soll failed.
    match compute_filter(&args) {
        Ok(result) => {
            for warning in &result.oversized_warnings {
                eprintln!("nextest-soll: warning: {warning}");
            }
            let skipped = result.total_test_targets - result.affected_test_targets;
            match &result.decision {
                RunDecision::Selective(filter) => {
                    eprintln!(
                        "nextest-soll: {affected} affected, {skipped} skipped (of {total} test targets)",
                        affected = result.affected_test_targets,
                        total = result.total_test_targets,
                    );
                    exec_nextest(Some(filter), &args.exclude, &args.nextest_args);
                }
                RunDecision::Skip => {
                    eprintln!(
                        "nextest-soll: 0 affected, {total} skipped (of {total} test targets)",
                        total = result.total_test_targets,
                    );
                }
            }
        }
        Err(FilterError::Config(msg)) => {
            eprintln!("nextest-soll: {msg}");
            std::process::exit(1);
        }
        Err(FilterError::Other(msg)) => {
            eprintln!("nextest-soll: falling back to full suite: {msg}");
            exec_nextest(None, &args.exclude, &args.nextest_args);
        }
    }
}

/// Runs the full soll pipeline: graph build, affected-set computation,
/// and filter extraction from annotations.
///
/// Returns `Ok(FilterResult)` with the filter and statistics. Returns
/// `Err(FilterError::Config)` for a broken `soll.toml` (caller exits 1), or
/// `Err(FilterError::Other)` on any other pipeline failure (caller falls back
/// to full suite).
fn compute_filter(args: &Args) -> Result<FilterResult, FilterError> {
    let cwd = std::env::current_dir().map_err(|e| format!("cannot determine cwd: {e}"))?;

    // Auto-enable rust_test_filters — users don't need to configure soll.toml.
    let (mut config, warnings) =
        SollConfig::load_or_default(&cwd, &OsFs).map_err(FilterError::Config)?;
    for warning in warnings {
        eprintln!("{warning}");
    }
    config.analysis.rust_test_filters = true;
    let manifest_deopt_enabled = config.affected.manifest_deopt;

    if let Some(member) = members_outside_root(&cwd).first() {
        return Err(FilterError::Other(format!(
            "workspace member {} is outside the soll root {}, so soll cannot see its changes",
            member.display(),
            cwd.display()
        )));
    }

    // Determine discovery mode: skip untracked files when --base or --changed is provided.
    let mode = if args.base.is_some() || !args.changed.is_empty() {
        soll_discovery::types::DiscoveryMode::GitTracked
    } else {
        soll_discovery::types::DiscoveryMode::Auto
    };

    // Skip base_ref when --changed is explicitly provided.
    let base_ref = if args.changed.is_empty() {
        args.base.as_deref()
    } else {
        None
    };

    let uncommitted =
        (args.changed.is_empty() && args.base.is_none() && !soll_discovery::ci::is_ci())
            .then(|| soll_discovery::GitSourceDiscovery::uncommitted_changes(&cwd))
            .transpose()
            .map_err(|e| e.to_string())?;

    // Build the plugin registry with defaults and config-driven overrides.
    let plugin_registry = PluginRegistry::new()
        .with_defaults()
        .with_config(&config.plugins)?;

    let graph_input = build_graph_with_overlay(
        &cwd,
        None,
        base_ref,
        mode,
        GraphBuildOptions {
            vfs: &OsFs,
            plugin_registry: &plugin_registry,
            registry_override: None,
            git_cache: None,
            config,
        },
        OverlayPolicy::Disabled,
        Some(RestoreRequest {
            candidates: args
                .changed
                .iter()
                .map(PathBuf::from)
                .chain(uncommitted.iter().flatten().cloned())
                .filter_map(|path| {
                    soll_core::path::RootRelativePath::from_absolute(&cwd.join(path), &cwd)
                })
                .map(|relative| relative.as_str().to_owned())
                .collect(),
            revision: args.base.clone(),
        }),
    )?;

    let snapshot = &graph_input.snapshot;
    let build_result = &graph_input.result;
    let graph = &build_result.graph;
    let interner = &build_result.interner;

    for notice in soll_discovery::GitSourceDiscovery::working_tree_notices(
        &graph_input.root,
        args.changed.is_empty(),
    ) {
        eprintln!("{notice}");
    }

    // Determine changed files from --changed flag or discovery snapshot.
    let changed_file_paths: Vec<PathBuf> = if !args.changed.is_empty() {
        args.changed.iter().map(PathBuf::from).collect()
    } else if let Some(uncommitted) = uncommitted {
        uncommitted
    } else {
        snapshot.changed_files.clone().unwrap_or_default()
    };

    // Resolve changed paths to FileIds via the interner.
    let mut changed_ids: Vec<FileId> = Vec::new();
    let mut root_relative_changed: Vec<PathBuf> = Vec::new();
    for path in &changed_file_paths {
        let abs = if path.is_absolute() {
            path.clone()
        } else {
            cwd.join(path)
        };
        if let Some(rel) = soll_core::path::RootRelativePath::from_absolute(&abs, &graph_input.root)
        {
            root_relative_changed.push(PathBuf::from(rel.as_str()));
            if let Some(id) = interner.lookup(rel.as_str()) {
                changed_ids.push(FileId::new(id));
            }
        }
    }

    // Compute the affected set.
    let mut affected = AffectedSet::compute_for_tests(&changed_ids, graph);
    let changed: Vec<String> = root_relative_changed
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    DirectoryDependents::of(graph).add_readers_of_changed(
        &mut affected,
        graph,
        interner,
        &changed,
        SelectionTask::Test,
    );
    let base_read_errors = BaseReadErrors::default();
    let (_, mut deopts) = resolve_changed_packages(
        &root_relative_changed,
        args.base.as_deref(),
        manifest_deopt_enabled,
        &graph_input.root,
        &base_read_errors,
    );
    for error in base_read_errors.take() {
        eprintln!("nextest-soll: {}: {}", error.code, error.message);
    }
    deopts.retain(|deopt| deopt.kind.is_cargo_input());
    for deopt in &deopts {
        eprintln!("nextest-soll: deopt: {}: {}", deopt.path, deopt.reason);
    }
    affected.apply_deopts_with_packages(graph, &deopts, &|_| false, SelectionTask::Test);

    let existing_packages = cargo_filter_member_names(&graph_input.root, &OsFs);
    let restored_ids: HashSet<FileId> = graph_input
        .restored
        .iter()
        .filter_map(|restored| interner.lookup(&restored.path))
        .map(FileId::new)
        .collect();

    // Count total test targets in the graph (nodes with nextest_filter annotations).
    let total_test_targets = count_test_targets(graph, &restored_ids, existing_packages.as_ref());

    // Extract nextest filter fragments from affected nodes.
    let fragments = extract_filter_fragments(
        affected.all_files(),
        graph,
        &restored_ids,
        existing_packages.as_ref(),
    );
    let affected_test_targets = fragments.len();
    let oversized_warnings = oversized_source_warnings(affected.all_files(), graph);

    // Wait for any background cache flush before the process is replaced by exec.
    graph_input.wait_for_flush();

    // Compose the final filter, deduplicating and excluding as needed.
    Ok(FilterResult {
        decision: compose_nextest_filter(&fragments, &args.exclude),
        total_test_targets,
        affected_test_targets,
        oversized_warnings,
    })
}

fn members_outside_root(root: &Path) -> Vec<PathBuf> {
    cargo_member_dirs(root, &OsFs)
        .unwrap_or_default()
        .into_iter()
        .filter(|dir| !dir.starts_with(root))
        .collect()
}

/// Counts all graph nodes that have a `rust.nextest_filter` annotation.
///
/// This gives the total number of test targets in the project, used to
/// report how many targets were skipped vs affected.
#[allow(clippy::disallowed_methods)]
fn count_test_targets(
    graph: &ImportGraph,
    restored: &HashSet<FileId>,
    existing_packages: Option<&HashSet<String>>,
) -> usize {
    graph
        .nodes()
        .filter(|node| {
            let Some(filter) = node.annotations.get(&NEXTEST_FILTER) else {
                return false;
            };
            !(restored.contains(&node.file_id) && names_missing_target(&filter, existing_packages))
        })
        .count()
}

fn names_missing_target(filter: &str, existing_packages: Option<&HashSet<String>>) -> bool {
    filter.contains(" & binary(")
        || extract_package_name(filter).is_some_and(|package| {
            existing_packages.is_some_and(|packages| !packages.contains(&package))
        })
}

/// Extracts nextest filter fragments from all affected graph nodes.
///
/// Reads the `rust.nextest_filter` annotation from each affected node. The
/// annotation value is a JSON-serialized string containing a nextest filter
/// expression fragment. Nodes without the annotation are silently skipped.
fn extract_filter_fragments(
    affected_files: &HashSet<FileId>,
    graph: &ImportGraph,
    restored: &HashSet<FileId>,
    existing_packages: Option<&HashSet<String>>,
) -> Vec<FilterFragment> {
    let mut fragments = Vec::new();
    for &file_id in affected_files {
        let Some(node) = graph.node(file_id) else {
            continue;
        };
        let Some(filter) = node.annotations.get(&NEXTEST_FILTER) else {
            continue;
        };
        if let Some(pkg) = extract_package_name(&filter) {
            if restored.contains(&file_id) && names_missing_target(&filter, existing_packages) {
                continue;
            }
            fragments.push(FilterFragment {
                package: pkg,
                filter,
            });
        }
    }
    fragments
}

fn oversized_source_warnings(affected_files: &HashSet<FileId>, graph: &ImportGraph) -> Vec<String> {
    let mut warnings: Vec<String> = affected_files
        .iter()
        .filter_map(|&file_id| graph.node(file_id))
        .filter(|node| node.annotations.get(&RUST_OVERSIZED).unwrap_or(false))
        .map(|node| {
            oversized_warning(
                node.path.as_str(),
                node.annotations.get(&NEXTEST_FILTER).as_deref(),
            )
        })
        .collect();
    warnings.sort();
    warnings
}

fn oversized_warning(path: &str, filter: Option<&str>) -> String {
    let consequence = match filter {
        None => "it has no filter of its own, so only the tests of the files that import it run",
        Some(filter) if filter.contains(" & binary(") => "running only its test binary",
        Some(_) => "running every test of its package",
    };
    format!(
        "{path} is above {MAX_TYPESCRIPT_PARSE_SIZE} bytes or deeper than {MAX_RUST_SYNTAX_DEPTH} syntax levels, so soll sees none of its tests; {consequence}"
    )
}

const REUSE_BUILD_ARGS: [&str; 2] = ["--archive-file", "--binaries-metadata"];

fn package_args(filter: Option<&str>, exclude: &[String], nextest_args: &[String]) -> Vec<String> {
    let cargo_args: Vec<&str> = nextest_args
        .iter()
        .map(String::as_str)
        .take_while(|arg| *arg != "--")
        .collect();
    let passes = |name: &str| {
        cargo_args.iter().any(|arg| {
            arg.strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
        })
    };
    if REUSE_BUILD_ARGS.iter().any(|name| passes(name)) {
        return Vec::new();
    }
    let root = std::env::current_dir().unwrap_or_default();
    let chose = user_chose_packages(nextest_args, &root);
    let has_workspace = || cargo_root_has_workspace(&root, &OsFs);
    let chose_workspace = passes("--workspace") || passes("--all");
    let adds_workspace = !chose_workspace
        && match filter {
            None => !exclude.is_empty() || !chose,
            Some(filter) => {
                !exclude.is_empty()
                    || !chose
                        && has_workspace()
                        && (passes("--exclude") || !main_builds_every_package(&root, filter))
            }
        };
    let mut args = Vec::new();
    if adds_workspace {
        args.push("--workspace".to_string());
    }
    for package in exclude {
        args.extend(["--exclude".to_string(), package.clone()]);
    }
    args
}

fn main_builds_every_package(root: &Path, filter: &str) -> bool {
    let built = cargo_default_member_packages(root, &OsFs);
    filter_packages(filter)
        .into_iter()
        .all(|name| built.iter().any(|package| package.name == name))
}

/// Builds and execs the `cargo nextest run` command.
///
/// When a filter expression is present, passes `--no-tests=pass` (so that
/// an empty test set doesn't fail) and `-E <filter>`. All exclude packages
/// and extra nextest args are forwarded.
///
/// On Unix, uses `exec()` to replace the process. On other platforms, spawns
/// the child and exits with its status code.
fn exec_nextest(filter: Option<&str>, exclude: &[String], nextest_args: &[String]) {
    let mut cmd = std::process::Command::new("cargo");
    cmd.args(["nextest", "run"]);

    cmd.args(package_args(filter, exclude, nextest_args));

    if let Some(filter) = filter {
        cmd.args(["--no-tests=pass", "-E", filter]);
    }

    cmd.args(nextest_args);

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = cmd.exec();
        eprintln!("Failed to exec cargo nextest: {err}");
        std::process::exit(1);
    }

    #[cfg(not(unix))]
    {
        let status = cmd.status().expect("Failed to run cargo nextest");
        std::process::exit(status.code().unwrap_or(1));
    }
}
