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
use filescope_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult};
use filescope_resolver::composite_discovery;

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
/// All values are non-negative because `u64` cannot underflow.
pub struct GraphTiming {
    /// Total elapsed time for the entire [`build_graph`] call.
    pub total_ms: u64,
    /// Time spent in fact extraction (parsing source files).
    pub parse_ms: u64,
    /// Time spent running the reducer pipeline (extension probing, workspace
    /// resolution, test classification, content hashing).
    pub resolve_ms: u64,
    /// Time spent building the base graph from extracted facts.
    pub graph_ms: u64,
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
) -> Result<GraphInput, String> {
    let total_start = Instant::now();

    // Phase 1: Discover source files.
    let snapshot = discover_sources(root, files_override, base_ref)?;

    // Phase 2: Discover workspace topology so the resolver can map bare
    // specifiers (e.g. "@scope/utils") to on-disk paths.
    let topology = composite_discovery::discover_topology(root, vfs);

    // Phase 3: Run the full facts pipeline, measuring each sub-phase.
    let (result, parse_ms, resolve_ms, graph_ms) =
        run_pipeline(&snapshot.all_files, root, &topology, vfs);

    let total_ms = total_start.elapsed().as_millis() as u64;

    Ok(GraphInput {
        result,
        root: root.to_path_buf(),
        snapshot,
        timing: GraphTiming {
            total_ms,
            parse_ms,
            resolve_ms,
            graph_ms,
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

/// Runs the [`FactsPipelineBuilder`] pipeline and returns timing breakdowns.
///
/// The pipeline cannot be decomposed into individually timed phases via the
/// public API, so we approximate by measuring the total duration and
/// attributing it entirely to `parse_ms` for now (the pipeline fuses fact
/// extraction and reduction). Sub-phase timing will become more granular once
/// the pipeline exposes instrumentation hooks.
///
/// Returns `(result, parse_ms, resolve_ms, graph_ms)`.
fn run_pipeline(
    files: &[PathBuf],
    root: &Path,
    topology: &WorkspaceTopology,
    vfs: &dyn Vfs,
) -> (GraphBuildResult, u64, u64, u64) {
    let pipeline_start = Instant::now();
    let result = FactsPipelineBuilder::new().build(files, root, topology, vfs);
    let pipeline_ms = pipeline_start.elapsed().as_millis() as u64;

    // The current FactsPipelineBuilder fuses all phases into a single call.
    // Attribute the entire pipeline duration to parse_ms; graph_ms and
    // resolve_ms remain zero until the pipeline exposes phase-level timing.
    (result, pipeline_ms, 0, 0)
}
