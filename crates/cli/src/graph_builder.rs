//! Shared graph construction entry point for all CLI sub-commands.
//!
//! [`build_graph`] is the single function that wires discovery, workspace
//! topology, and the full [`FactsPipelineBuilder`] pipeline together. Both
//! `affected` and `inspect` sub-commands delegate to this function so that
//! the pipeline is only implemented once.
//!
//! The heavy caching orchestration is handled by [`CachedGraphBuilder`] from
//! `soll-graph`. This module is a thin adapter that constructs the builder
//! with CLI-specific flags and converts the result to CLI's output types.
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
use std::sync::Arc;

use rustc_hash::FxHashSet;

use soll_core::config::SollConfig;
use soll_core::vfs::Vfs;
use soll_core::WorkspaceTopology;
use soll_discovery::types::{DiscoveryMode, SourceSnapshot};
use soll_discovery::{DiscoveryOptions, ExplicitSources, GitSourceDiscovery, SourceDiscovery};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_git_index::CacheValidator;
use soll_graph::cached_builder::{BuildPhases, CachedGraphBuilder, RestoredPath};
use soll_graph::compose::compose_pipeline;
use soll_graph::dirty_overlay::{OverlayFallback, OverlayPolicy};
use soll_graph::facts_pipeline::{
    BuildTiming, FactsPipelineBuilder, GraphBuildResult, ParseTimingProfile, PipelineInput,
};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::pipeline::PipelineAttribution;
use soll_plugin::registry::PluginRegistry;
use soll_resolver::composite_discovery::discover_topology_with_files;
use soll_resolver::extension_probing::{build_extension_index, ExtensionIndex};
use soll_store::git_cache::GitCache;
use soll_store::traits::BlobCache;

/// Deleted paths that the caller reports as changed.
///
/// [`build_graph_with_overlay`] restores each candidate that is gone from the
/// working tree, with its content at `revision`, so that the files that import
/// it keep an edge to it. `revision` defaults to the base ref, then to `HEAD` or the merge base with the default branch.
#[derive(Debug, Clone)]
pub struct RestoreRequest {
    /// Root-relative paths of the changed files.
    pub candidates: Vec<String>,
    /// Revision that holds the last content of a deleted path.
    pub revision: Option<String>,
}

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
    /// Handle to the background cache flush thread, if one was spawned.
    ///
    /// Callers should call [`GraphInput::wait_for_flush`] after they have
    /// finished using the graph (e.g. after printing CLI output) to ensure
    /// the cache is persisted before the process exits.
    pub flush_handle: Option<std::thread::JoinHandle<()>>,
    /// Build intermediates kept alive so that the process exit frees them.
    pub discard: soll_graph::cached_builder::Discard,
    /// Root-relative paths of uncommitted edits that the graph covers with
    /// their committed edges. Empty unless the overlay path was taken.
    pub overlay_dirty: Vec<String>,
    /// Reason that a dirty working tree did not take the overlay path.
    pub overlay_fallback: Option<OverlayFallback>,
    /// Deleted paths that the build restored as files.
    pub restored: Vec<RestoredPath>,
}

impl GraphInput {
    /// Blocks until the background cache flush completes.
    ///
    /// No-op if no flush was spawned (e.g. caching disabled).
    /// Call this after producing output but before process exit so the
    /// cache file is written to disk.
    pub fn wait_for_flush(self) {
        if let Some(handle) = self.flush_handle {
            let _ = handle.join();
        }
    }
}

/// Per-phase wall-clock timing breakdown in milliseconds.
///
/// Populated by [`build_graph`] from [`std::time::Instant`] measurements.
/// All values are non-negative because `u64` cannot underflow. The reducer
/// group fields carry per-reducer breakdowns from the pipeline.
pub struct GraphTiming {
    /// Total elapsed time for the entire [`build_graph`] call in milliseconds.
    pub total_ms: u64,
    /// Time spent enumerating source files (git index read / dirwalk) in milliseconds.
    pub listing_ms: u64,
    /// Time spent computing changed files (tree diff against base ref) in milliseconds.
    /// Zero when change detection was not requested.
    pub diff_ms: u64,
    /// Time spent in workspace topology discovery in milliseconds.
    pub topology_ms: u64,
    /// Time spent building the root-relative file set (FxHashSet) in milliseconds.
    pub file_set_ms: u64,
    /// Time spent building the extension index for single-lookup resolution in milliseconds.
    pub extension_index_ms: u64,
    /// Time spent building the CacheValidator from the OID snapshot in milliseconds.
    pub cache_validator_ms: u64,
    /// Wall-clock time for the pipeline call (facts + base_graph + reducers + clone) in milliseconds.
    pub pipeline_ms: u64,
    /// Time spent flushing the cache to disk (OID snapshot + write) in milliseconds.
    pub cache_flush_ms: u64,
    /// Granular timing from the facts pipeline phases.
    pub build: BuildTiming,
    /// Non-overlapping build phases in microseconds.
    pub phases: BuildPhases,
    /// Microseconds spent deriving registries and the builder before the build call.
    pub setup_us: u64,
    /// Microseconds between the end of the build's own clock and its return (drops).
    pub exit_us: u64,
    /// Per-file parse timing profile with p95 outliers.
    pub parse_timing: ParseTimingProfile,
    /// Number of files served from the path-only tier-1 cache (git-unchanged).
    pub cache_tier1_hits: u64,
    /// Number of files served from the content-addressed tier-2 cache.
    pub cache_tier2_hits: u64,
    /// Number of files that required a full parse (cache miss).
    pub cache_misses: u64,
    /// Cumulative microseconds spent reading from the cache across all threads.
    pub cache_read_us: u64,
    /// Cumulative microseconds spent writing to the cache in the merge phase.
    pub cache_write_us: u64,
}

/// Pipeline-level options for [`build_graph`] and [`build_graph_with_mode`].
///
/// Groups the parameters that configure how the graph is built (VFS backend,
/// fact collectors, cache, feature flags) as opposed to _what_ is built
/// (root, files, base-ref, discovery mode).
pub struct GraphBuildOptions<'a> {
    /// Filesystem abstraction; pass `&OsFs` in production, `&MemoryFs` in tests.
    pub vfs: &'a dyn Vfs,
    /// Plugin registry that provides fact collectors and reducers.
    ///
    /// The CLI builds a `PluginRegistry` (with defaults and config-driven
    /// overrides), then passes it here. [`build_graph_with_mode`] derives
    /// both a `FactCollectorRegistry` and `PluginReducers` from it.
    pub plugin_registry: &'a PluginRegistry,
    /// Optional fact collector registry override from the legacy `--collectors`
    /// flag. When `Some`, this registry takes precedence over the one derived
    /// from `plugin_registry`. When `None`, the plugin-derived registry is used.
    pub registry_override: Option<FactCollectorRegistry>,
    /// Git-aware cache for blob lookups and manifest resolution.
    ///
    /// When present, the pipeline uses the git-aware blob store for
    /// content-addressed cache lookups and writes a per-commit manifest
    /// after the build completes (if the tree is clean).
    /// Pass `None` to disable git-aware caching.
    pub git_cache: Option<Arc<GitCache>>,
    /// Pipeline configuration controlling which reducers are active.
    pub config: SollConfig,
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
/// - `cache` — optional facts cache for three-tier parse avoidance. Pass `None`
///   to disable caching.
///
/// # Errors
///
/// Returns `Err(String)` when discovery fails (e.g., not inside a git repo
/// and no `files_override` was provided).
pub fn build_graph(
    root: &Path,
    files_override: Option<Vec<PathBuf>>,
    base_ref: Option<&str>,
    opts: GraphBuildOptions<'_>,
) -> Result<GraphInput, String> {
    build_graph_with_mode(root, files_override, base_ref, DiscoveryMode::Auto, opts)
}

/// Like [`build_graph`] but accepts an explicit [`DiscoveryMode`].
///
/// Use [`DiscoveryMode::GitTracked`] to skip the untracked-file dirwalk
/// when only committed files are relevant (e.g., CI-like `affected` runs).
pub fn build_graph_with_mode(
    root: &Path,
    files_override: Option<Vec<PathBuf>>,
    base_ref: Option<&str>,
    mode: DiscoveryMode,
    opts: GraphBuildOptions<'_>,
) -> Result<GraphInput, String> {
    build_graph_with_overlay(
        root,
        files_override,
        base_ref,
        mode,
        opts,
        OverlayPolicy::Disabled,
        None,
    )
}

/// Like [`build_graph_with_mode`] and lets the build reuse the cached graph
/// of HEAD for an uncommitted edit of tracked source files.
///
/// With `overlay` set to [`OverlayPolicy::Seeds`] of the root-relative paths
/// that the caller seeds its closure with, [`GraphInput::overlay_dirty`] lists
/// the edited paths when the overlay path was taken. Each of them is in the
/// seeds. The caller must follow no symbol pruning through them.
///
/// With `restore` set, [`GraphInput::restored`] lists the deleted paths of
/// `restore` and of the base ref diff that the graph has as files. The caller treats them like the
/// dirty paths of the overlay.
pub fn build_graph_with_overlay(
    root: &Path,
    files_override: Option<Vec<PathBuf>>,
    base_ref: Option<&str>,
    mode: DiscoveryMode,
    opts: GraphBuildOptions<'_>,
    overlay: OverlayPolicy,
    restore: Option<RestoreRequest>,
) -> Result<GraphInput, String> {
    let setup_start = std::time::Instant::now();
    // Derive fact collector registry: use the legacy --collectors override if
    // present, otherwise build from the plugin registry.
    let fact_registry = opts
        .registry_override
        .unwrap_or_else(|| opts.plugin_registry.build_fact_registry());

    // Derive plugin reducers from the plugin registry.
    let plugin_reducers = opts.plugin_registry.build_reducers();

    let mut builder = CachedGraphBuilder::new(root, opts.config)
        .with_discovery_mode(mode)
        .with_manifest_write(true)
        .with_oid_snapshot(true)
        .with_source_hash(soll_source_hash().to_owned())
        .with_registry(fact_registry)
        .with_plugin_reducers(plugin_reducers);

    builder = builder.with_overlay(overlay);
    if let Some(restore) = restore {
        builder = builder.with_restore_candidates(restore.candidates, restore.revision);
    }

    if let Some(gc) = opts.git_cache {
        builder = builder.with_git_cache(gc);
    }
    if let Some(files) = files_override {
        builder = builder.with_files(files);
    }
    if let Some(base) = base_ref {
        builder = builder.with_base_ref(base.to_owned());
    }

    let setup_us = setup_start.elapsed().as_micros() as u64;
    let build_start = std::time::Instant::now();
    let cached = builder.build(opts.vfs, &mut ReducerCache::new())?;
    let exit_us = (build_start.elapsed().as_micros() as u64).saturating_sub(cached.timing.total_us);

    // Convert CachedBuildTiming → GraphTiming
    let timing = GraphTiming {
        total_ms: cached.timing.total_ms,
        listing_ms: cached.timing.listing_ms,
        diff_ms: cached.timing.diff_ms,
        topology_ms: cached.timing.topology_ms,
        file_set_ms: cached.timing.file_set_ms,
        extension_index_ms: cached.timing.extension_index_ms,
        cache_validator_ms: cached.timing.cache_validator_ms,
        pipeline_ms: cached.timing.pipeline_ms,
        cache_flush_ms: cached.timing.cache_flush_ms,
        build: cached.timing.build,
        phases: cached.timing.phases,
        setup_us,
        exit_us,
        parse_timing: cached.timing.parse_timing,
        cache_tier1_hits: cached.timing.cache_tier1_hits,
        cache_tier2_hits: cached.timing.cache_tier2_hits,
        cache_misses: cached.timing.cache_misses,
        cache_read_us: cached.timing.cache_read_us,
        cache_write_us: cached.timing.cache_write_us,
    };

    Ok(GraphInput {
        result: cached.result,
        root: cached.root,
        snapshot: cached.snapshot,
        timing,
        flush_handle: cached.flush_handle,
        discard: cached.discard,
        overlay_dirty: cached.overlay_dirty,
        overlay_fallback: cached.overlay_fallback,
        restored: cached.restored,
    })
}

/// Output of [`build_graph_for_diagnose`].
pub struct DiagnoseBuild {
    /// The fully built graph with its diagnostics.
    pub result: GraphBuildResult,
    /// Which reducer resolved how many specifiers.
    pub attribution: PipelineAttribution,
    /// Root-relative paths of the discovered files.
    pub files: Vec<String>,
    /// Workspace package topology of the run.
    pub topology: WorkspaceTopology,
}

/// File discovery, topology and cache state that every `diagnose` build of one repository shares.
///
/// [`DiagnoseInputs::discover`] reads the file list, the workspace topology, the git
/// index and the facts cache once. [`DiagnoseInputs::build`] then runs only the facts
/// and graph steps, so the per-plugin builds of `diagnose` skip the repeated discovery.
/// The value is read-only after discovery and safe to share between threads.
pub struct DiagnoseInputs {
    snapshot: SourceSnapshot,
    file_set: FxHashSet<String>,
    topology: WorkspaceTopology,
    extension_index: ExtensionIndex,
    git_cache: Option<Arc<GitCache>>,
    cache_validator: Option<CacheValidator>,
    index_sizes: Option<rustc_hash::FxHashMap<String, u32>>,
}

impl DiagnoseInputs {
    /// Discovers the files, topology and cache state of the repository at `root`.
    ///
    /// Runs full discovery in [`DiscoveryMode::Auto`]. Resolution and graph caches stay
    /// off so the full reducer chain runs and records attribution.
    pub fn discover(root: &Path, vfs: &dyn Vfs) -> Result<Self, String> {
        let snapshot = discover_sources(root, None, None, DiscoveryMode::Auto)?;
        let file_set: FxHashSet<String> = snapshot.all_files_relative.iter().cloned().collect();
        let topology =
            discover_topology_with_files(root, vfs, Some(&snapshot.all_files), Some(&file_set));
        let extension_index = build_extension_index(&file_set);
        let git_cache: Option<Arc<GitCache>> = GitCache::open(root).map(Arc::new);
        let cache_validator = build_cache_validator(&snapshot, git_cache.as_ref());
        let index_sizes = snapshot.git_index.as_ref().map(|idx| {
            idx.entries()
                .iter()
                .filter_map(|e| {
                    let path = std::str::from_utf8(e.path.as_slice()).ok()?;
                    Some((path.to_owned(), e.stat.size))
                })
                .collect()
        });
        Ok(Self {
            snapshot,
            file_set,
            topology,
            extension_index,
            git_cache,
            cache_validator,
            index_sizes,
        })
    }

    /// Builds the import graph with pipeline attribution for one plugin registry.
    ///
    /// Returns `(GraphBuildResult, PipelineAttribution)`: the graph is fully built and
    /// the attribution records which reducer resolved each specifier.
    pub fn build(
        &self,
        root: &Path,
        vfs: &dyn Vfs,
        plugin_registry: &PluginRegistry,
        config: SollConfig,
    ) -> (GraphBuildResult, PipelineAttribution) {
        let pipeline_input = PipelineInput {
            files: &self.snapshot.all_files,
            root,
            topology: &self.topology,
            vfs,
            file_set: Some(&self.file_set),
            extension_index: Some(&self.extension_index),
            cache_validator: self.cache_validator.as_ref(),
            index_sizes: self.index_sizes.as_ref(),
            blob_cache: self
                .git_cache
                .as_ref()
                .map(|gc| gc.as_ref() as &dyn BlobCache),
            resolved_manifest: None,
            source_hash: None,
        };

        let fact_registry = plugin_registry.build_fact_registry();
        let pipeline = compose_pipeline(&config, plugin_registry.build_reducers());

        let builder = FactsPipelineBuilder::new()
            .with_registry(fact_registry)
            .with_pipeline(pipeline)
            .with_config(config);

        let (result, _timing, attribution) =
            builder.build_with_attribution(&pipeline_input, &mut ReducerCache::new());
        (result, attribution)
    }

    /// Builds like [`DiagnoseInputs::build`] and keeps the file list and the topology.
    ///
    /// The generated-file setup of `diagnose` reads both next to the graph.
    pub fn build_diagnose(
        &self,
        root: &Path,
        vfs: &dyn Vfs,
        plugin_registry: &PluginRegistry,
        config: SollConfig,
    ) -> DiagnoseBuild {
        let (result, attribution) = self.build(root, vfs, plugin_registry, config);
        DiagnoseBuild {
            result,
            attribution,
            files: self.snapshot.all_files_relative.clone(),
            topology: self.topology.clone(),
        }
    }
}

/// Builds the import graph with pipeline attribution for the `diagnose` command.
///
/// Discovers the repository with [`DiagnoseInputs::discover`] and builds once with
/// [`DiagnoseInputs::build_diagnose`]. Callers that build several times should keep the
/// [`DiagnoseInputs`] and call [`DiagnoseInputs::build`] for each registry.
pub fn build_graph_for_diagnose(
    root: &Path,
    vfs: &dyn Vfs,
    plugin_registry: &PluginRegistry,
    config: SollConfig,
) -> Result<DiagnoseBuild, String> {
    let inputs = DiagnoseInputs::discover(root, vfs)?;
    Ok(inputs.build_diagnose(root, vfs, plugin_registry, config))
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
    mode: DiscoveryMode,
) -> Result<SourceSnapshot, String> {
    let options = DiscoveryOptions {
        mode,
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

/// Builds a [`CacheValidator`] from the snapshot's git index and the stored OID snapshot.
///
/// Uses `GitCache::load_oid_snapshot` from the git-dir storage.
///
/// Returns `None` when:
/// - The snapshot has no git index (explicit files, or index parse failed)
/// - No cache is provided (neither git-aware nor legacy)
/// - Neither cache has a stored OID snapshot
fn build_cache_validator(
    snapshot: &SourceSnapshot,
    git_cache: Option<&Arc<GitCache>>,
) -> Option<CacheValidator> {
    let git_index = snapshot.git_index.as_ref()?;
    let gc = git_cache?;
    let stored_oids = gc.load_oid_snapshot()?;
    Some(CacheValidator::new(git_index, &stored_oids))
}

/// Returns the compile-time source hash of the soll binary.
///
/// Computed by `build.rs` from all Rust source files under `crates/` plus
/// `Cargo.lock`. Changes when soll's code or dependencies change.
fn soll_source_hash() -> &'static str {
    env!("SOLL_SOURCE_HASH")
}
