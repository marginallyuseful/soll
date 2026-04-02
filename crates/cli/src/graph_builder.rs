//! Shared graph construction entry point for all CLI sub-commands.
//!
//! [`build_graph`] is the single function that wires discovery, workspace
//! topology, and the full [`FactsPipelineBuilder`] pipeline together. Both
//! `affected` and `inspect` sub-commands delegate to this function so that
//! the pipeline is only implemented once.
//!
//! # Filesystem access
//!
//! All filesystem operations flow through the [`Vfs`] trait so that callers
//! can substitute a [`MemoryFs`] in tests without touching the real disk.
//!
//! # Discovery
//!
//! When `files_override` is `Some`, those paths bypass git discovery entirely.
//! When `files_override` is `None`, [`GitSourceDiscovery`] is used to find
//! all tracked files under `root`.

use std::path::{Path, PathBuf};
use std::time::Instant;

use filescope_core::vfs::Vfs;
use filescope_core::workspace::WorkspaceTopology;
use filescope_discovery::types::SourceSnapshot;
use filescope_discovery::{DiscoveryOptions, ExplicitSources, GitSourceDiscovery, SourceDiscovery};
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_graph::facts_pipeline::{
    BuildTiming, FactsPipelineBuilder, GraphBuildResult, ParseTimingProfile,
};
use filescope_resolver::composite_discovery::discover_topology_with_files;

/// Output of a single graph construction run.
///
/// Carries the fully built import graph, the discovery snapshot (used by the
/// `affected` command to determine which files changed), the workspace root,
/// and per-phase wall-clock timing for the JSON output envelope.
pub struct GraphInput {
    /// The fully constructed import graph with parsed files and diagnostics.
    pub result: GraphBuildResult,
    /// Absolute path to the workspace root.
    pub root: PathBuf,
    /// Discovery snapshot: all discovered files and, optionally, changed files.
    pub snapshot: SourceSnapshot,
    /// Per-phase wall-clock timing for the JSON output envelope.
    pub timing: GraphTiming,
}

/// Per-phase wall-clock timing breakdown in milliseconds.
///
/// Populated by [`build_graph`] from [`std::time::Instant`] measurements.
/// All values are non-negative because `u64` cannot underflow. The reducer
/// group fields carry per-reducer breakdowns from the pipeline.
pub struct GraphTiming {
    /// Total elapsed time for the entire [`build_graph`] call in milliseconds.
    pub total_ms: u64,
    /// Time spent in source file discovery (git or explicit) in milliseconds.
    pub discovery_ms: u64,
    /// Time spent in workspace topology discovery in milliseconds.
    pub topology_ms: u64,
    /// Granular timing from the facts pipeline phases.
    pub build: BuildTiming,
    /// Per-file parse timing profile with p95 outliers.
    pub parse_timing: ParseTimingProfile,
}

/// Builds the import graph from the workspace root.
///
/// This is the single entry point for all CLI sub-commands. It runs discovery,
/// workspace topology construction, and the full [`FactsPipelineBuilder`]
/// pipeline, returning a [`GraphInput`] with the result and timing breakdown.
///
/// # Arguments
///
/// - `root` — absolute path to the workspace root directory.
/// - `files_override` — when `Some`, these files bypass git discovery.
///   When `None`, [`GitSourceDiscovery`] discovers all tracked files.
/// - `base_ref` — when `Some`, the discovery layer computes changed files via
///   `git diff <base_ref>...HEAD`. Ignored when `files_override` is `Some`.
/// - `vfs` — filesystem abstraction; pass `&OsFs` in production,
///   `&MemoryFs` in tests.
/// - `registry` — fact collector registry to use during extraction. Pass an
///   empty registry to skip all collectors (core import/export only).
///
/// # Errors
///
/// Returns `Err(String)` when discovery fails (e.g., not inside a git repo
/// and no `files_override` was provided).
pub fn build_graph(
    root: &Path,
    files_override: Option<Vec<PathBuf>>,
    base_ref: Option<&str>,
    vfs: &dyn Vfs,
    registry: FactCollectorRegistry,
) -> Result<GraphInput, String> {
    let total_start = Instant::now();

    // Phase 1: Discover source files — measure wall-clock time.
    let discovery_start = Instant::now();
    let snapshot = discover_sources(root, files_override, base_ref)?;
    let discovery_ms = discovery_start.elapsed().as_millis() as u64;

    // Phase 2: Discover workspace topology so the resolver can map bare
    // specifiers (e.g. "@scope/utils") to on-disk paths — measure wall-clock time.
    // Pass the discovered file list so topology can derive candidate dirs from
    // package.json paths instead of walking the filesystem.
    let topology_start = Instant::now();
    let topology = discover_topology_with_files(root, vfs, Some(&snapshot.all_files));
    let topology_ms = topology_start.elapsed().as_millis() as u64;

    // Phase 3: Run the full facts pipeline — returns granular BuildTiming.
    let (result, build_timing) = run_pipeline(&snapshot.all_files, root, &topology, vfs, registry);

    let total_ms = total_start.elapsed().as_millis() as u64;
    let parse_timing = result.parse_timing.clone();

    Ok(GraphInput {
        result,
        root: root.to_path_buf(),
        snapshot,
        timing: GraphTiming {
            total_ms,
            discovery_ms,
            topology_ms,
            build: build_timing,
            parse_timing,
        },
    })
}

/// Discovers source files using either explicit overrides or git.
///
/// When `files_override` is `Some`, wraps the provided paths in
/// [`ExplicitSources`] so that no git command is executed.
/// When `None`, delegates to [`GitSourceDiscovery`] which inspects the git
/// index (and optionally the working tree in local mode).
fn discover_sources(
    root: &Path,
    files_override: Option<Vec<PathBuf>>,
    base_ref: Option<&str>,
) -> Result<SourceSnapshot, String> {
    let options = DiscoveryOptions {
        base_ref: base_ref.map(str::to_owned),
        ..Default::default()
    };

    if let Some(files) = files_override {
        ExplicitSources::new(files)
            .discover(root, &options)
            .map_err(|e| format!("discovery failed: {e}"))
    } else {
        GitSourceDiscovery::new()
            .discover(root, &options)
            .map_err(|e| format!("discovery failed: {e}"))
    }
}

/// Runs the [`FactsPipelineBuilder`] pipeline and returns the result with timing.
///
/// Returns `(result, build_timing)` where `build_timing` contains per-phase
/// and per-reducer breakdowns from the full facts pipeline.
fn run_pipeline(
    files: &[PathBuf],
    root: &Path,
    topology: &WorkspaceTopology,
    vfs: &dyn Vfs,
    registry: FactCollectorRegistry,
) -> (GraphBuildResult, BuildTiming) {
    FactsPipelineBuilder::new()
        .with_registry(registry)
        .build(files, root, topology, vfs)
}
