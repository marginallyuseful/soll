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
use std::sync::Arc;
use std::time::Instant;

use rustc_hash::FxHashSet;

use filescope_core::config::FilescopeConfig;
use filescope_core::vfs::Vfs;
use filescope_discovery::types::{DiscoveryMode, SourceSnapshot};
use filescope_discovery::{DiscoveryOptions, ExplicitSources, GitSourceDiscovery, SourceDiscovery};
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_git_index::CacheValidator;
use filescope_graph::facts_pipeline::{
    BuildTiming, FactsPipelineBuilder, GraphBuildResult, ParseTimingProfile, PipelineInput,
};
use filescope_graph::reducer::cache::ReducerCache;
use filescope_graph::reducer::pipeline::PipelineAttribution;
use filescope_resolver::composite_discovery::discover_topology_with_files;
use filescope_resolver::extension_probing::build_extension_index;
use filescope_store::traits::FactsCache;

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
    /// Wall-clock time for the `run_pipeline` call (facts + base_graph + reducers + clone) in milliseconds.
    pub pipeline_ms: u64,
    /// Time spent flushing the cache to disk (OID snapshot + write) in milliseconds.
    pub cache_flush_ms: u64,
    /// Granular timing from the facts pipeline phases.
    pub build: BuildTiming,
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
    /// Fact collector registry to use during extraction. Pass an empty registry
    /// to skip all collectors (core import/export only).
    pub registry: FactCollectorRegistry,
    /// Optional facts cache for three-tier parse avoidance. Pass `None` to disable.
    pub cache: Option<Arc<dyn FactsCache>>,
    /// Pipeline configuration controlling which reducers are active.
    pub config: FilescopeConfig,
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
    let total_start = Instant::now();

    // Phase 1: Discover source files.
    let snapshot = discover_sources(root, files_override, base_ref, mode)?;

    // Phase 2: Build a normalized file set for O(1) extension-probe lookups
    // and topology entry-point probing. Built before topology discovery so it
    // can be passed to entry-point probing, eliminating up to 6 VFS is_file()
    // calls per package. Use pre-computed root-relative paths from the snapshot
    // instead of re-deriving them via normalize_path + RootRelativePath::from_absolute.
    let file_set_start = Instant::now();
    let file_set: FxHashSet<String> = snapshot.all_files_relative.iter().cloned().collect();
    let file_set_ms = file_set_start.elapsed().as_millis() as u64;

    // Phase 3: Discover workspace topology so the resolver can map bare
    // specifiers (e.g. "@scope/utils") to on-disk paths — measure wall-clock time.
    // Pass the discovered file list so topology can derive candidate dirs from
    // package.json paths instead of walking the filesystem. Pass file_set so
    // entry-point probing uses O(1) set lookups instead of VFS is_file() calls.
    let topology_start = Instant::now();
    let topology =
        discover_topology_with_files(root, opts.vfs, Some(&snapshot.all_files), Some(&file_set));
    let topology_ms = topology_start.elapsed().as_millis() as u64;

    // Phase 3.5: Build CacheValidator from the git index + stored OID snapshot.
    // Files that pass both the OID check and filesystem stat check can use
    // the fast tier-1 path-only cache lookup (no VFS read, no hashing).
    let cache_validator_start = Instant::now();
    let cache_validator = build_cache_validator(&snapshot, &opts.cache);
    let cache_validator_ms = cache_validator_start.elapsed().as_millis() as u64;

    // Build the extension index for single-lookup resolution (replaces
    // up to 5 hash probes per specifier with 1).
    let ext_index_start = Instant::now();
    let extension_index = build_extension_index(&file_set);
    let extension_index_ms = ext_index_start.elapsed().as_millis() as u64;

    // Build a map of git index file sizes so the parallel extraction phase can
    // skip oversized files without a stat syscall. Only present when the git
    // index is available from the discovery snapshot.
    let index_sizes: Option<rustc_hash::FxHashMap<String, u32>> =
        snapshot.git_index.as_ref().map(|idx| {
            idx.entries()
                .iter()
                .filter_map(|e| {
                    let path = std::str::from_utf8(e.path.as_slice()).ok()?;
                    Some((path.to_owned(), e.stat.size))
                })
                .collect()
        });

    let pipeline_input = PipelineInput {
        files: &snapshot.all_files,
        root,
        topology: &topology,
        vfs: opts.vfs,
        file_set: Some(&file_set),
        extension_index: Some(&extension_index),
        cache_validator: cache_validator.as_ref(),
        index_sizes: index_sizes.as_ref(),
    };
    let pipeline_start = Instant::now();
    let (result, build_timing) = run_pipeline(
        &pipeline_input,
        opts.registry,
        opts.cache.clone(),
        opts.config,
        &mut ReducerCache::new(),
    );
    let pipeline_ms = pipeline_start.elapsed().as_millis() as u64;

    // Phase 4: Flush the cache with OID snapshot from the git index.
    let cache_flush_start = Instant::now();
    if let Some(ref c) = opts.cache {
        let head_rev = resolve_head_rev(root);

        // Store the OID snapshot from the git index so next run can build
        // a CacheValidator without re-reading HEAD tree.
        if let Some(ref index) = snapshot.git_index {
            let pairs: Vec<(&str, &[u8; 20])> = index.oid_pairs().collect();
            c.store_oid_snapshot(&pairs);
        }

        c.flush(head_rev.as_deref());
    }
    let cache_flush_ms = cache_flush_start.elapsed().as_millis() as u64;

    let total_ms = total_start.elapsed().as_millis() as u64;
    let parse_timing = result.parse_timing.clone();

    let listing_ms = snapshot.listing_ms;
    let diff_ms = snapshot.diff_ms;

    Ok(GraphInput {
        result,
        root: root.to_path_buf(),
        snapshot,
        timing: GraphTiming {
            total_ms,
            listing_ms,
            diff_ms,
            topology_ms,
            file_set_ms,
            extension_index_ms,
            cache_validator_ms,
            pipeline_ms,
            cache_flush_ms,
            cache_tier1_hits: build_timing.cache_tier1_hits,
            cache_tier2_hits: build_timing.cache_tier2_hits,
            cache_misses: build_timing.cache_misses,
            cache_read_us: build_timing.cache_read_us,
            cache_write_us: build_timing.cache_write_us,
            build: build_timing,
            parse_timing,
        },
    })
}

/// Builds the import graph with pipeline attribution for the `diagnose` command.
///
/// Runs full discovery in [`DiscoveryMode::Auto`], then builds the graph
/// via [`FactsPipelineBuilder::build_with_attribution`] so the caller
/// can inspect which reducers resolved which specifiers.
///
/// Returns `(GraphBuildResult, PipelineAttribution)` — the graph is
/// fully built and the attribution records are available for analysis.
pub fn build_graph_for_diagnose(
    root: &Path,
    vfs: &dyn Vfs,
    registry: FactCollectorRegistry,
    config: FilescopeConfig,
) -> Result<(GraphBuildResult, PipelineAttribution), String> {
    let snapshot = discover_sources(root, None, None, DiscoveryMode::Auto)?;

    // Build file_set before topology so entry-point probing uses O(1) set
    // lookups instead of VFS is_file() calls. Use pre-computed root-relative
    // paths from the snapshot instead of re-deriving them.
    let file_set: FxHashSet<String> = snapshot.all_files_relative.iter().cloned().collect();

    let topology =
        discover_topology_with_files(root, vfs, Some(&snapshot.all_files), Some(&file_set));

    let extension_index = build_extension_index(&file_set);

    let pipeline_input = PipelineInput {
        files: &snapshot.all_files,
        root,
        topology: &topology,
        vfs,
        file_set: Some(&file_set),
        extension_index: Some(&extension_index),
        cache_validator: None,
        index_sizes: None,
    };

    let builder = FactsPipelineBuilder::new()
        .with_registry(registry)
        .with_config(config);

    let (result, _timing, attribution) =
        builder.build_with_attribution(&pipeline_input, &mut ReducerCache::new());

    Ok((result, attribution))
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

/// Runs the [`FactsPipelineBuilder`] pipeline and returns the result with timing.
///
/// Returns `(result, build_timing)` where `build_timing` contains per-phase
/// and per-reducer breakdowns from the full facts pipeline.
fn run_pipeline(
    input: &PipelineInput<'_>,
    registry: FactCollectorRegistry,
    cache: Option<Arc<dyn FactsCache>>,
    config: FilescopeConfig,
    reducer_cache: &mut ReducerCache,
) -> (GraphBuildResult, BuildTiming) {
    let mut builder = FactsPipelineBuilder::new()
        .with_registry(registry)
        .with_config(config);
    if let Some(c) = cache {
        builder = builder.with_cache(c);
    }
    builder.build(input, reducer_cache)
}

/// Builds a [`CacheValidator`] from the snapshot's git index and the stored OID snapshot.
///
/// Returns `None` when:
/// - The snapshot has no git index (explicit files, or index parse failed)
/// - No cache is provided
/// - The cache has no stored OID snapshot
fn build_cache_validator(
    snapshot: &SourceSnapshot,
    cache: &Option<Arc<dyn FactsCache>>,
) -> Option<CacheValidator> {
    let git_index = snapshot.git_index.as_ref()?;
    let cache = cache.as_ref()?;
    let stored_oids = cache.load_oid_snapshot()?;
    Some(CacheValidator::new(git_index, &stored_oids))
}

/// Resolves the current HEAD revision without shelling out.
///
/// Reads `.git/HEAD` (handling worktrees where `.git` is a file), follows
/// symbolic refs to loose ref files, and falls back to packed-refs.
/// Returns `None` on any I/O error or unrecognised format.
fn resolve_head_rev(root: &Path) -> Option<String> {
    let git_dir = root.join(".git");
    // Handle worktree: .git might be a file
    let actual_git_dir = if git_dir.is_file() {
        let content = std::fs::read_to_string(&git_dir).ok()?;
        let gitdir = content.strip_prefix("gitdir: ")?.trim();
        PathBuf::from(gitdir)
    } else {
        git_dir
    };
    let head = std::fs::read_to_string(actual_git_dir.join("HEAD")).ok()?;
    let trimmed = head.trim();
    if !trimmed.starts_with("ref: ") {
        // Detached HEAD — already a hex SHA.
        return Some(trimmed.to_string());
    }
    let ref_path = trimmed.strip_prefix("ref: ")?;
    // Try loose ref file.
    if let Ok(oid) = std::fs::read_to_string(actual_git_dir.join(ref_path)) {
        return Some(oid.trim().to_string());
    }
    // packed-refs fallback.
    let packed = std::fs::read_to_string(actual_git_dir.join("packed-refs")).ok()?;
    for line in packed.lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some((oid, name)) = line.split_once(' ') {
            if name == ref_path {
                return Some(oid.to_string());
            }
        }
    }
    None
}
