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
use filescope_core::path::{normalize_path, RootRelativePath};
use filescope_core::vfs::Vfs;
use filescope_discovery::types::{DiscoveryMode, SourceSnapshot};
use filescope_discovery::{DiscoveryOptions, ExplicitSources, GitSourceDiscovery, SourceDiscovery};
use filescope_facts::custom::registry::FactCollectorRegistry;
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
    /// Time spent computing the git-unchanged set for tier-1 cache in milliseconds.
    pub git_unchanged_ms: u64,
    /// Time spent building the file set and extension index in milliseconds.
    pub index_build_ms: u64,
    /// Time spent flushing the facts cache to disk in milliseconds.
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

    // Phase 2: Discover workspace topology so the resolver can map bare
    // specifiers (e.g. "@scope/utils") to on-disk paths — measure wall-clock time.
    // Pass the discovered file list so topology can derive candidate dirs from
    // package.json paths instead of walking the filesystem.
    let topology_start = Instant::now();
    let topology = discover_topology_with_files(root, opts.vfs, Some(&snapshot.all_files));
    let topology_ms = topology_start.elapsed().as_millis() as u64;

    // Phase 2.5: Compute git-unchanged set when a cache is available.
    // Files that are unchanged between the cached revision and HEAD can use
    // the fast tier-1 path-only cache lookup (no VFS read, no hashing).
    // Also returns the resolved HEAD rev so we can reuse it for cache flush
    // without a redundant gix::open().
    let git_unchanged_start = Instant::now();
    let (git_unchanged, head_rev) = match compute_git_unchanged_set(root, &opts.cache, &snapshot) {
        Some((set, rev)) => (Some(set), rev),
        None => (None, None),
    };
    let git_unchanged_ms = git_unchanged_start.elapsed().as_millis() as u64;

    // Phase 3: Run the full facts pipeline — returns granular BuildTiming.
    // Build a normalized file set for O(1) extension-probe lookups.
    let index_build_start = Instant::now();
    let mut file_set: FxHashSet<String> =
        FxHashSet::with_capacity_and_hasher(snapshot.all_files.len(), Default::default());
    for p in &snapshot.all_files {
        if let Some(rel) = RootRelativePath::from_absolute(&normalize_path(p), root) {
            file_set.insert(rel.as_str().to_owned());
        }
    }
    // Build the extension index for single-lookup resolution (replaces
    // up to 5 hash probes per specifier with 1).
    let extension_index = build_extension_index(&file_set);
    let index_build_ms = index_build_start.elapsed().as_millis() as u64;
    let pipeline_input = PipelineInput {
        files: &snapshot.all_files,
        root,
        topology: &topology,
        vfs: opts.vfs,
        file_set: Some(&file_set),
        extension_index: Some(&extension_index),
        git_unchanged: git_unchanged.as_ref(),
    };
    let (result, build_timing) = run_pipeline(
        &pipeline_input,
        opts.registry,
        opts.cache.clone(),
        opts.config,
        &mut ReducerCache::new(),
    );

    // Phase 4: Flush the cache with the HEAD revision resolved during Phase 2.5.
    // When no HEAD rev was resolved (e.g. no cache, or gix failed), fall back to
    // resolve_head_rev_fast which uses a cheap subprocess.
    let cache_flush_start = Instant::now();
    if let Some(ref c) = opts.cache {
        let rev = head_rev.or_else(|| resolve_head_rev_fast(root));
        c.flush(rev.as_deref());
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
            git_unchanged_ms,
            index_build_ms,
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

    let topology = discover_topology_with_files(root, vfs, Some(&snapshot.all_files));

    let mut file_set: FxHashSet<String> =
        FxHashSet::with_capacity_and_hasher(snapshot.all_files.len(), Default::default());
    for p in &snapshot.all_files {
        if let Some(rel) = RootRelativePath::from_absolute(&normalize_path(p), root) {
            file_set.insert(rel.as_str().to_owned());
        }
    }

    let extension_index = build_extension_index(&file_set);

    let pipeline_input = PipelineInput {
        files: &snapshot.all_files,
        root,
        topology: &topology,
        vfs,
        file_set: Some(&file_set),
        extension_index: Some(&extension_index),
        git_unchanged: None,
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

/// Computes the set of files unchanged between the cached git revision and HEAD.
///
/// When a cache is provided and has a stored revision, this function opens the
/// gix repo once, diffs the cached revision tree against the HEAD tree, and returns
/// the complement: all files from `snapshot.all_files` that do NOT appear in the
/// diff. The resolved HEAD rev is returned alongside the unchanged set so the
/// caller can reuse it for cache flush without a redundant `gix::open()`.
///
/// Returns `None` when:
/// - No cache is provided
/// - The cache has no stored revision
/// - The stored revision cannot be resolved (e.g. after a force push)
/// - Any gix operation fails
fn compute_git_unchanged_set(
    root: &Path,
    cache: &Option<Arc<dyn FactsCache>>,
    snapshot: &SourceSnapshot,
) -> Option<(FxHashSet<PathBuf>, Option<String>)> {
    let cache = cache.as_ref()?;
    let cached_rev = cache.stored_revision()?;

    // Start with all files as unchanged.
    let mut unchanged: FxHashSet<PathBuf> =
        FxHashSet::with_capacity_and_hasher(snapshot.all_files.len(), Default::default());
    for f in &snapshot.all_files {
        unchanged.insert(f.clone());
    }

    // Fast path: if cached_rev matches HEAD, the tree diff is empty — no files
    // changed in git since the last cache flush. Skip the expensive gix tree walk.
    // Use git rev-parse subprocess (~5ms) instead of gix::open (~200ms for large repos).
    let head_rev = resolve_head_rev_fast(root);
    if head_rev.as_deref() != Some(cached_rev.as_str()) {
        // Slow path: open gix once and diff cached_rev..HEAD trees to find changed files.
        // The repo handle is opened here — the single gix::open in the entire pipeline.
        let repo = gix::open(root).ok()?;
        let changed_in_git = compute_git_changed_paths(&repo, root, &cached_rev)?;
        for changed in &changed_in_git {
            unchanged.remove(changed);
        }
        // Resolve HEAD rev from the already-open repo handle (free — no second open).
        let resolved_head = repo
            .rev_parse_single("HEAD")
            .ok()
            .map(|id| id.detach().to_hex().to_string());
        let final_head = resolved_head.or(head_rev);

        // Also subtract dirty files (staged + unstaged working tree changes).
        if let Some(dirty) = compute_working_tree_dirty_files(root) {
            for d in &dirty {
                unchanged.remove(d);
            }
        }

        return Some((unchanged, final_head));
    }

    // Fast path continued: cached_rev == HEAD, so head_rev is already known.
    // Also subtract dirty files (staged + unstaged working tree changes).
    if let Some(dirty) = compute_working_tree_dirty_files(root) {
        for d in &dirty {
            unchanged.remove(d);
        }
    }

    Some((unchanged, head_rev))
}

/// Computes files with working tree modifications (staged + unstaged).
///
/// A single `git diff --name-only HEAD` subprocess covers both staged and
/// unstaged changes because it compares the working tree against HEAD. Any
/// file whose index entry or working-tree content differs from the HEAD tree
/// appears in the output. There is no need for a separate `--cached` call:
/// staged changes already differ from HEAD when viewed from the working tree.
///
/// Returns absolute paths for every dirty file, or `None` on any error.
fn compute_working_tree_dirty_files(root: &Path) -> Option<Vec<PathBuf>> {
    let output = std::process::Command::new("git")
        .args(["diff", "--name-only", "HEAD"])
        .current_dir(root)
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let files: Vec<PathBuf> = stdout
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| root.join(line))
        .collect();

    Some(files)
}

/// Diffs two git trees (cached_rev vs HEAD) and returns absolute paths of changed files.
///
/// Takes a pre-opened `&gix::Repository` to avoid redundant `gix::open()` calls.
/// Uses the same gix tree-diff pattern as `crates/discovery/src/git.rs` but as a
/// standalone helper. Returns `None` on any error (unreachable rev, etc.).
fn compute_git_changed_paths(
    repo: &gix::Repository,
    root: &Path,
    cached_rev: &str,
) -> Option<Vec<PathBuf>> {
    let base_id = repo.rev_parse_single(cached_rev).ok()?.detach();
    let head_id = repo.rev_parse_single("HEAD").ok()?.detach();

    let base_tree = repo.find_object(base_id).ok()?.peel_to_tree().ok()?;
    let head_tree = repo.find_object(head_id).ok()?.peel_to_tree().ok()?;

    let mut recorder = gix_diff::tree::Recorder::default();
    gix_diff::tree(
        gix_object::TreeRefIter::from_bytes(&base_tree.data),
        gix_object::TreeRefIter::from_bytes(&head_tree.data),
        gix_diff::tree::State::default(),
        &repo.objects,
        &mut recorder,
    )
    .ok()?;

    use gix_diff::tree::recorder::Change as RecChange;
    let files: Vec<PathBuf> = recorder
        .records
        .iter()
        .filter_map(|change| {
            let (path, mode) = match change {
                RecChange::Addition {
                    path, entry_mode, ..
                } => (path, entry_mode),
                RecChange::Deletion {
                    path, entry_mode, ..
                } => (path, entry_mode),
                RecChange::Modification {
                    path, entry_mode, ..
                } => (path, entry_mode),
            };
            if mode.is_tree() {
                return None;
            }
            let rel = gix::path::from_bstr(gix::bstr::BStr::new(path.as_slice()));
            Some(root.join(rel))
        })
        .collect();

    Some(files)
}

/// Fast HEAD resolution via `git rev-parse` subprocess.
///
/// Much cheaper than `gix::open()` for large repos (~5ms vs ~200ms) because
/// it avoids reading the full git index. Used for the quick cached_rev == HEAD
/// comparison in the cache fast path.
fn resolve_head_rev_fast(root: &Path) -> Option<String> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}
