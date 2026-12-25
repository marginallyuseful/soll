//! Shared graph construction with multi-tier caching orchestration.
//!
//! [`CachedGraphBuilder`] extracts the sophisticated caching logic from the CLI
//! into a reusable component that both CLI and NAPI bindings can call. It
//! orchestrates manifest resolution, blob cache, graph cache, topology cache,
//! resolution cache, extension index cache, and interner seeding — reducing
//! graph build time from ~6.7s to ~354ms on warm runs (93K-file monorepo).
//!
//! # Usage
//!
//! ```ignore
//! let result = CachedGraphBuilder::new(root, config)
//!     .with_git_cache(git_cache)
//!     .with_files(files)
//!     .build(&vfs, &mut reducer_cache)?;
//! ```

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;
use xxhash_rust::xxh3::xxh3_64;

use soll_core::config::SollConfig;
use soll_core::path::RootRelativePath;
use soll_core::vfs::Vfs;
use soll_core::workspace::WorkspacePackage;
use soll_core::WorkspaceTopology;
use soll_core::{DiagnosticBag, ErrorCode};
use soll_discovery::types::{DiscoveryMode, SourceSnapshot};
use soll_discovery::{
    DiscoveryOptions, ExplicitSources, GitSourceDiscovery, RevisionTree, SourceDiscovery,
};
use soll_facts::collection::{effective_fingerprint, FACTS_EXTRACTION_VERSION};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_git_index::{scan_working_tree_recorded, CacheValidator, GitIndex, WorkingTreeScan};

use crate::compose::{compose_pipeline, PluginReducers};
use crate::dirty_overlay::{overlay_edit_blocker, OverlayFallback, OverlayPolicy};
use crate::dirty_paths_vfs::DirtyPathsVfs;
use crate::facts_pipeline::{
    BuildTiming, FactsPipelineBuilder, GraphBuildResult, ParseTimingProfile, PipelineInput,
    StampedResolutions,
};
use crate::file_set_hash::order_independent_hash;
use crate::graph_cache::{
    diagnostics_from_cached, diagnostics_to_cached, graph_from_cached, graph_to_cached,
};
use crate::reducer::builtins::resolve_utils::is_relative_specifier;
use crate::reducer::cache::ReducerCache;
use crate::reducer::pipeline::Pipeline;
use crate::reducer::types::{CacheScope, SpecifierResolution};
use crate::restored_paths_vfs::RestoredPathsVfs;

use soll_resolver::composite_discovery::discover_topology_with_files;
use soll_resolver::extension_probing::build_extension_index;
use soll_resolver::typescript::strip_vite_query;
use soll_store::gc;
use soll_store::git_cache::{GitCache, ManifestWriteData};
use soll_store::plugin_store::read_snapshot_bytes;
use soll_store::traits::BlobCache;
use soll_store::types::{
    CachedCacheScope, CachedResolution, GraphCacheFile, ResolutionCacheEntry, ResolvedManifest,
    CACHE_SCHEMA_VERSION,
};

/// Builder for constructing import graphs with full multi-tier caching.
///
/// Encapsulates the caching orchestration logic that was previously embedded
/// in the CLI. Supports manifest resolution, blob cache, graph cache, topology
/// cache, resolution cache, extension index cache, and interner seeding.
///
/// Both CLI and NAPI bindings can use this builder to get identical caching
/// behavior without duplicating the orchestration logic.
///
/// # Example
///
/// ```ignore
/// let result = CachedGraphBuilder::new(root, config)
///     .with_git_cache(git_cache)
///     .with_registry(registry)
///     .with_files(files)
///     .build(&vfs, &mut reducer_cache)?;
/// ```
pub struct CachedGraphBuilder {
    /// Absolute path to the workspace root.
    root: PathBuf,
    /// Pipeline configuration controlling which reducers are active.
    config: SollConfig,
    /// Git-aware cache for blob lookups and manifest resolution.
    git_cache: Option<Arc<GitCache>>,
    /// Fact collector registry override. When `None`, defaults are used.
    registry: Option<FactCollectorRegistry>,
    /// Explicit file list that bypasses git discovery.
    files_override: Option<Vec<PathBuf>>,
    /// Base ref for change detection (e.g. `"main"`, `"HEAD~1"`).
    base_ref: Option<String>,
    /// How the discoverer should collect files.
    discovery_mode: DiscoveryMode,
    /// Whether to write the manifest after a successful build.
    write_manifest: bool,
    /// Whether to store the OID snapshot after discovery.
    store_oid_snapshot: bool,
    /// Compile-time source hash of the soll binary for cache invalidation.
    source_hash: Option<String>,
    /// Plugin-contributed reducers to include in the pipeline.
    ///
    /// When `None`, the pipeline runs with only core reducers. Callers with
    /// a `PluginRegistry` should call `registry.build_reducers()` and pass
    /// the result via [`with_plugin_reducers`](Self::with_plugin_reducers).
    plugin_reducers: Option<PluginReducers>,
    dirty_overlay: OverlayPolicy,
    restore: Option<(Vec<String>, Option<String>)>,
    #[cfg(test)]
    pub(crate) after_early_scan: Option<Box<dyn FnOnce() + Send>>,
}

/// Result of a cached graph build.
///
/// Contains the fully built import graph plus all intermediate artifacts
/// (topology, file set, extension index, timing) that callers may need
/// for downstream processing or cache writes.
pub struct CachedBuildResult {
    /// The fully constructed import graph with parsed files and diagnostics.
    pub result: GraphBuildResult,
    /// Absolute path to the workspace root.
    pub root: PathBuf,
    /// Discovery snapshot: all discovered files and, optionally, changed files.
    pub snapshot: SourceSnapshot,
    /// Resolved workspace topology (package boundaries, aliases).
    pub topology: WorkspaceTopology,
    /// Normalized root-relative file set for O(1) lookups.
    pub file_set: FxHashSet<String>,
    /// Extension index for single-lookup resolution.
    pub extension_index: FxHashMap<String, String>,
    /// Per-phase wall-clock timing breakdown.
    pub timing: CachedBuildTiming,
    /// Handle to the background cache flush thread, if one was spawned.
    ///
    /// Callers should call `flush_handle.join()` after producing output
    /// but before process exit to ensure the cache is persisted to disk.
    pub flush_handle: Option<JoinHandle<()>>,
    /// Build intermediates that nothing reads after the build.
    ///
    /// Dropping them frees tens of milliseconds of heap on a large graph. A
    /// caller that exits the process right after printing can keep this value
    /// alive until exit instead of paying for the frees.
    pub discard: Discard,
    /// Root-relative paths of the uncommitted edits that the overlay path
    /// covers, sorted. Empty when the graph is a full build or a clean cache hit.
    ///
    /// The graph then has the edges of HEAD for these files. A caller that
    /// computes an affected set must treat each of them as changed.
    pub overlay_dirty: Vec<String>,
    /// Reason that the overlay path was not taken for a dirty working tree.
    ///
    /// `None` when the overlay path was taken, when the tree has no dirty
    /// tracked path, or when the caller did not allow the overlay.
    pub overlay_fallback: Option<OverlayFallback>,
    /// Deleted paths that the build restored as files, sorted by path.
    ///
    /// The graph has a node for each of them, with the edges that point at
    /// it. A caller that computes an affected set must treat each of them as
    /// changed and must follow no symbol pruning through them. A restored
    /// path is not a file of the working tree, so a caller leaves it out of a
    /// list of files to run.
    pub restored: Vec<RestoredPath>,
}

/// A deleted path that the build restored as a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredPath {
    /// Root-relative path with forward slashes.
    pub path: String,
    /// Whether the revision that the build reads has a file at `path`.
    ///
    /// When `false` the restored file is empty, and the build knows nothing
    /// about it except that the caller reports it as changed.
    pub in_revision: bool,
}

/// Heap-heavy build intermediates handed back to the caller to drop when convenient.
#[derive(Default)]
pub struct Discard(Vec<Box<dyn std::any::Any + Send>>);

impl Discard {
    fn keep<T: Send + 'static>(&mut self, value: T) {
        self.0.push(Box::new(value));
    }
}

impl CachedBuildResult {
    /// Creates an empty result for graceful failure handling.
    ///
    /// Use this when the build cannot proceed but the caller needs a valid
    /// `CachedBuildResult` structure (e.g. to return timing data even on
    /// failure). The graph is empty with zero nodes and edges.
    pub fn empty(root: &Path) -> Self {
        Self {
            result: GraphBuildResult {
                graph: crate::types::ImportGraph::new(),
                parsed_files: HashMap::new(),
                diagnostics: DiagnosticBag::new(),
                interner: soll_core::Interner::new(),
                parse_timing: ParseTimingProfile::default(),
                content_hashes: Vec::new(),
            },
            root: root.to_path_buf(),
            snapshot: SourceSnapshot {
                all_files: Vec::new(),
                all_files_relative: Vec::new(),
                changed_files: None,
                listing_ms: 0,
                diff_ms: 0,
                git_index: None,
            },
            topology: WorkspaceTopology::empty(),
            file_set: FxHashSet::default(),
            extension_index: FxHashMap::default(),
            timing: CachedBuildTiming::default(),
            flush_handle: None,
            discard: Discard::default(),
            overlay_dirty: Vec::new(),
            overlay_fallback: None,
            restored: Vec::new(),
        }
    }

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

/// Non-overlapping wall-clock phases of [`CachedGraphBuilder::build`] in microseconds.
///
/// Every field covers a distinct stretch of the build, so the fields sum to
/// the build's wall time up to the few untimed statements between phases.
#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildPhases {
    /// Source discovery (git index read, listing, optional tree diff).
    pub discovery_us: u64,
    /// Root-relative file set construction.
    pub file_set_us: u64,
    /// Manifest lookup and decode (`GitCache::resolve_manifest`).
    pub manifest_load_us: u64,
    /// Topology from the manifest or full discovery.
    pub topology_us: u64,
    /// OID snapshot load and `CacheValidator` construction.
    pub cache_validator_us: u64,
    /// Extension index from the manifest or rebuild.
    pub extension_index_us: u64,
    /// HEAD revision lookup.
    pub head_rev_us: u64,
    /// Graph invalidation key and cached graph decode.
    pub graph_cache_us: u64,
    /// Stat pass comparing the working tree with the git index.
    pub working_tree_us: u64,
    /// Index size map construction.
    pub index_sizes_us: u64,
    /// Resolution cache load and invalidation.
    pub resolution_cache_us: u64,
    /// Interner seeding from the manifest string table.
    pub interner_seed_us: u64,
    /// Fact collection and preset discovery.
    pub facts_us: u64,
    /// Base graph construction.
    pub base_graph_us: u64,
    /// Pre-resolved entry materialization and pipeline composition.
    pub pre_resolved_us: u64,
    /// All reducers (`Pipeline::execute`).
    pub reducers_us: u64,
    /// Result assembly after the reducers.
    pub assembly_us: u64,
    /// Pipeline call time not covered by the four pipeline phases above.
    pub pipeline_other_us: u64,
    /// Blob store flush.
    pub blob_flush_us: u64,
    /// OID snapshot write.
    pub oid_snapshot_us: u64,
    /// Construction of the manifest entries and the graph encoding.
    pub manifest_encode_us: u64,
    /// Manifest serialization and write.
    pub manifest_write_us: u64,
    /// Check that the git index matches the HEAD tree before cache writes.
    pub tree_clean_us: u64,
    /// Stale manifest pruning.
    pub prune_us: u64,
}

impl BuildPhases {
    /// Sum of all phase fields in microseconds.
    pub fn sum_us(&self) -> u64 {
        self.discovery_us
            + self.file_set_us
            + self.manifest_load_us
            + self.topology_us
            + self.cache_validator_us
            + self.extension_index_us
            + self.head_rev_us
            + self.graph_cache_us
            + self.working_tree_us
            + self.index_sizes_us
            + self.resolution_cache_us
            + self.interner_seed_us
            + self.facts_us
            + self.base_graph_us
            + self.pre_resolved_us
            + self.reducers_us
            + self.assembly_us
            + self.pipeline_other_us
            + self.blob_flush_us
            + self.tree_clean_us
            + self.oid_snapshot_us
            + self.manifest_encode_us
            + self.manifest_write_us
            + self.prune_us
    }
}

fn since_us(start: Instant) -> u64 {
    start.elapsed().as_micros() as u64
}

/// Per-phase wall-clock timing breakdown in milliseconds.
///
/// Populated by [`CachedGraphBuilder::build`] from [`std::time::Instant`]
/// measurements. All values are non-negative because `u64` cannot underflow.
#[derive(Default)]
pub struct CachedBuildTiming {
    /// Non-overlapping phases in microseconds.
    pub phases: BuildPhases,
    /// Total elapsed time of the build call in microseconds, taken before it returns.
    pub total_us: u64,
    /// Total elapsed time for the entire build call in milliseconds.
    pub total_ms: u64,
    /// Time spent enumerating source files (git index read / dirwalk) in milliseconds.
    pub listing_ms: u64,
    /// Time spent computing changed files (tree diff against base ref) in milliseconds.
    pub diff_ms: u64,
    /// Time spent in workspace topology discovery in milliseconds.
    pub topology_ms: u64,
    /// Time spent building the root-relative file set in milliseconds.
    pub file_set_ms: u64,
    /// Time spent building the extension index in milliseconds.
    pub extension_index_ms: u64,
    /// Time spent building the CacheValidator from the OID snapshot in milliseconds.
    pub cache_validator_ms: u64,
    /// Wall-clock time for the pipeline call (facts + base_graph + reducers) in milliseconds.
    pub pipeline_ms: u64,
    /// Time spent flushing the cache to disk in milliseconds.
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

impl CachedGraphBuilder {
    /// Creates a new builder with the given root and config.
    ///
    /// All optional fields default to `None` / `false` / `DiscoveryMode::Auto`.
    /// Use the `with_*` methods to configure caching, discovery, and registry.
    pub fn new(root: &Path, config: SollConfig) -> Self {
        Self {
            root: root.to_path_buf(),
            config,
            git_cache: None,
            registry: None,
            files_override: None,
            base_ref: None,
            discovery_mode: DiscoveryMode::Auto,
            write_manifest: true,
            store_oid_snapshot: true,
            source_hash: None,
            plugin_reducers: None,
            dirty_overlay: OverlayPolicy::Disabled,
            restore: None,
            #[cfg(test)]
            after_early_scan: None,
        }
    }

    /// Sets the git-aware cache for blob lookups and manifest resolution.
    ///
    /// When present, the pipeline uses the git-aware blob store for
    /// content-addressed cache lookups and writes a per-commit manifest
    /// after the build completes (if the tree is clean).
    pub fn with_git_cache(mut self, cache: Arc<GitCache>) -> Self {
        self.git_cache = Some(cache);
        self
    }

    /// Sets the fact collector registry override.
    ///
    /// When provided, replaces the default registry (all built-in collectors).
    /// Pass an empty registry to skip all collectors (core import/export only).
    pub fn with_registry(mut self, registry: FactCollectorRegistry) -> Self {
        self.registry = Some(registry);
        self
    }

    /// Sets explicit files that bypass git discovery.
    ///
    /// When provided, these files are used directly without running git.
    pub fn with_files(mut self, files: Vec<PathBuf>) -> Self {
        self.files_override = Some(files);
        self
    }

    /// Sets the base ref for change detection (e.g. `"main"`, `"HEAD~1"`).
    ///
    /// When set, the discovery layer computes changed files via tree diff.
    /// Ignored when `files_override` is set.
    pub fn with_base_ref(mut self, base_ref: String) -> Self {
        self.base_ref = Some(base_ref);
        self
    }

    /// Sets the discovery mode controlling how files are collected.
    ///
    /// Defaults to `DiscoveryMode::Auto`. Use `GitTracked` for CI-like
    /// runs that only need committed files.
    pub fn with_discovery_mode(mut self, mode: DiscoveryMode) -> Self {
        self.discovery_mode = mode;
        self
    }

    /// Controls whether to write a manifest after a successful build.
    ///
    /// Defaults to `true`. Set to `false` to skip manifest writes
    /// (useful for one-off builds or benchmarking).
    pub fn with_manifest_write(mut self, enabled: bool) -> Self {
        self.write_manifest = enabled;
        self
    }

    /// Controls whether to store the OID snapshot after discovery.
    ///
    /// Defaults to `true`. Set to `false` to skip OID snapshot writes.
    pub fn with_oid_snapshot(mut self, enabled: bool) -> Self {
        self.store_oid_snapshot = enabled;
        self
    }

    /// Sets the compile-time source hash for cache invalidation.
    ///
    /// When set, the source hash is included in cache keys so that
    /// upgrading soll invalidates cached parse results.
    pub fn with_source_hash(mut self, hash: String) -> Self {
        self.source_hash = Some(hash);
        self
    }

    /// Sets the plugin-contributed reducers to include in the pipeline.
    ///
    /// When provided, these reducers are composed once into the pipeline that
    /// the build passes to [`FactsPipelineBuilder::with_pipeline`].
    /// When not set, the pipeline runs with only core reducers.
    pub fn with_plugin_reducers(mut self, reducers: PluginReducers) -> Self {
        self.plugin_reducers = Some(reducers);
        self
    }

    /// Sets what the build does with an uncommitted edit of tracked files.
    ///
    /// With [`OverlayPolicy::Seeds`], the build returns the cached graph of
    /// HEAD when every dirty path is in the seeds, is a modified tracked
    /// source file, is no config file, and the graph has no config annotation
    /// for it. It lists the dirty paths in [`CachedBuildResult::overlay_dirty`].
    /// The edges of a dirty file are then the edges of HEAD, so the caller must
    /// follow no symbol pruning through them. Any other dirty set keeps the
    /// full rebuild. [`OverlayPolicy::Blocked`] keeps the full rebuild and
    /// reports its reason in [`CachedBuildResult::overlay_fallback`].
    pub fn with_overlay(mut self, policy: OverlayPolicy) -> Self {
        self.dirty_overlay = policy;
        self
    }

    /// Restores deleted changed paths in the build.
    ///
    /// `paths` are root-relative paths that the caller reports as changed and
    /// that may be deleted. `revision` holds their last content. Without this
    /// call the build restores nothing and a deleted path has no node.
    ///
    /// A path that is gone from the working tree and from the file list is
    /// restored for this build: it is a file again, with its content at
    /// `revision` (the base ref, else the revision of
    /// [`revision_of_deleted_paths`]) or empty when the revision has none. The changed paths of the base ref diff are
    /// candidates without this call. A restored build reads no graph cache
    /// and writes no manifest, because its file set is not that of a commit.
    pub fn with_restore_candidates(mut self, paths: Vec<String>, revision: Option<String>) -> Self {
        self.restore = Some((paths, revision));
        self
    }

    /// Builds the import graph with full multi-tier caching.
    ///
    /// Runs discovery, workspace topology, extension index, cache validation,
    /// the full [`FactsPipelineBuilder`] pipeline, and cache flush. Returns a
    /// [`CachedBuildResult`] containing the graph and all intermediate artifacts.
    ///
    /// # Arguments
    ///
    /// - `vfs` — filesystem abstraction; pass `&OsFs` in production,
    ///   `&MemoryFs` in tests.
    /// - `reducer_cache` — mutable reference to the cross-rebuild reducer cache.
    ///
    /// # Errors
    ///
    /// Returns `Err(String)` when discovery fails (e.g., not inside a git repo
    /// and no `files_override` was provided).
    pub fn build(
        mut self,
        vfs: &dyn Vfs,
        reducer_cache: &mut ReducerCache,
    ) -> Result<CachedBuildResult, String> {
        let total_start = Instant::now();

        // Compute the config hash up front before `self.config` is moved into the pipeline.
        let config_hash = manifest_config_hash(&self.config, self.source_hash.as_deref());

        let mut phases = BuildPhases::default();

        // Phase 1: Discover source files.
        let discovery_start = Instant::now();
        let mut snapshot = discover_sources(
            &self.root,
            self.files_override,
            self.base_ref.as_deref(),
            self.discovery_mode,
        )?;
        let restored_contents = match &self.restore {
            Some((candidates, revision)) => restore_deleted_paths(
                &self.root,
                &mut snapshot,
                candidates,
                revision.as_deref().or(self.base_ref.as_deref()),
            ),
            _ => Vec::new(),
        };
        let restored: Vec<RestoredPath> = restored_contents
            .iter()
            .map(|(path, content)| RestoredPath {
                path: path.clone(),
                in_revision: content.is_some(),
            })
            .collect();
        let has_restored = !restored.is_empty();
        phases.discovery_us = since_us(discovery_start);

        // Phase 2: Build a normalized file set for O(1) extension-probe lookups
        // and topology entry-point probing.
        let file_set_start = Instant::now();
        let file_set: FxHashSet<String> = snapshot.all_files_relative.iter().cloned().collect();
        let file_set_ms = file_set_start.elapsed().as_millis() as u64;
        phases.file_set_us = since_us(file_set_start);

        let working_tree_start = Instant::now();
        let mut working_tree_scan: Option<WorkingTreeScan> = None;
        let mut dirty_tracked_paths: FxHashSet<String> = FxHashSet::default();
        if let (Some(index), Some(git_cache)) =
            (snapshot.git_index.as_ref(), self.git_cache.as_ref())
        {
            let scan = scan_working_tree_recorded(index, &self.root, &git_cache.racy_record_dir());
            dirty_tracked_paths = dirty_tracked_paths_of(index, &scan, git_cache);
            working_tree_scan = Some(scan);
        }
        phases.working_tree_us = since_us(working_tree_start);
        #[cfg(test)]
        if let Some(hook) = self.after_early_scan.take() {
            hook();
        }
        let dirty_paths_vfs;
        let vfs: &dyn Vfs = if dirty_tracked_paths.is_empty() {
            vfs
        } else {
            dirty_paths_vfs =
                DirtyPathsVfs::new(vfs, self.root.clone(), dirty_tracked_paths.clone());
            &dirty_paths_vfs
        };

        let restored_paths_vfs;
        let vfs: &dyn Vfs = if has_restored {
            restored_paths_vfs = RestoredPathsVfs::new(
                vfs,
                self.root.clone(),
                restored_contents
                    .into_iter()
                    .map(|(path, content)| (path, content.unwrap_or_default()))
                    .collect(),
            );
            &restored_paths_vfs
        } else {
            vfs
        };

        // Resolve the best available manifest from the git-aware cache.
        let manifest_start = Instant::now();
        let registry_fp = self
            .registry
            .as_ref()
            .map(|r| r.fingerprint())
            .unwrap_or_else(|| FactCollectorRegistry::new().with_defaults().fingerprint());
        let versioned_source_hash = if self.config.cache.source_versioned {
            self.source_hash.as_deref()
        } else {
            None
        };
        let collector_fp = effective_fingerprint(&registry_fp, versioned_source_hash);
        let mut resolved_manifest = self.git_cache.as_ref().and_then(|gc| {
            gc.resolve_manifest(100, CACHE_SCHEMA_VERSION, &collector_fp, config_hash)
        });
        phases.manifest_load_us = since_us(manifest_start);

        // Phase 3.5: Build CacheValidator from the git index + stored OID snapshot.
        let cache_validator_start = Instant::now();
        let mut cache_validator = build_cache_validator(&snapshot, self.git_cache.as_ref());
        if let (Some(index), Some(validator), Some(scan)) = (
            snapshot.git_index.as_ref(),
            cache_validator.as_mut(),
            working_tree_scan.as_ref(),
        ) {
            validator.apply_scan(index, scan);
        }
        let cache_validator_ms = cache_validator_start.elapsed().as_millis() as u64;
        phases.cache_validator_us = since_us(cache_validator_start);

        // Resolve HEAD revision once — used for both graph invalidation key
        // and cache flush.
        let head_rev_start = Instant::now();
        let head_rev = resolve_head_rev(&self.root);
        phases.head_rev_us = since_us(head_rev_start);

        let topology_start = Instant::now();
        let (topology, topology_changed) = resolve_topology(
            &self.root,
            vfs,
            &snapshot,
            &file_set,
            resolved_manifest.as_ref(),
        );
        let topology_ms = topology_start.elapsed().as_millis() as u64;
        phases.topology_us = since_us(topology_start);

        let graph_cache_start = Instant::now();

        // Graph cache check: on exact manifest hit with no OID changes, try to
        // load the graph from the manifest.
        let pipeline = compose_pipeline(
            &self.config,
            self.plugin_reducers
                .take()
                .unwrap_or_else(PluginReducers::empty),
        );
        let graph_inv_key = graph_invalidation_key(
            &file_set,
            &self.config,
            &pipeline,
            head_rev.as_deref(),
            self.source_hash.as_deref(),
            &self.root,
        );
        let has_oid_changes = cache_validator.as_ref().is_none_or(|v| v.has_oid_changes());

        let graph_cache_candidate = !has_oid_changes
            && resolved_manifest
                .as_ref()
                .is_some_and(|m| m.changed_since.is_none() && m.graph_bytes.is_some());
        let working_tree_matches_index = graph_cache_candidate
            && working_tree_scan
                .as_ref()
                .is_some_and(WorkingTreeScan::all_match);
        let default_collectors;
        let collectors = match self.registry.as_ref() {
            Some(registry) => registry,
            None => {
                default_collectors = FactCollectorRegistry::new().with_defaults();
                &default_collectors
            }
        };
        let mut overlay_decision = match &self.dirty_overlay {
            _ if dirty_tracked_paths.is_empty() => None,
            OverlayPolicy::Disabled => None,
            OverlayPolicy::Blocked(reason) => Some(Err(*reason)),
            OverlayPolicy::Seeds(_) if has_restored => Some(Err(OverlayFallback::NotSourceEdit)),
            OverlayPolicy::Seeds(seeds) => Some(overlay_dirty_paths(
                &self.root,
                &file_set,
                collectors,
                &dirty_tracked_paths,
                seeds,
                resolved_manifest.as_ref(),
                cache_validator.as_ref(),
            )),
        };
        let overlay_candidate = matches!(overlay_decision, Some(Ok(_)));

        let mut discard = Discard::default();
        let graph_cache_usable = !has_restored && !topology_changed;
        let mut cached_graph = (graph_cache_usable
            && (working_tree_matches_index || overlay_candidate))
            .then(|| cached_graph_file(resolved_manifest.as_ref(), graph_inv_key))
            .flatten();
        if let (Some(Ok(paths)), Some(graph)) = (&overlay_decision, &cached_graph) {
            if !working_tree_matches_index && has_config_node(graph, paths, collectors) {
                overlay_decision = Some(Err(OverlayFallback::ConfigInput));
                cached_graph = None;
            }
        }
        let cached_result = cached_graph
            .and_then(|graph| cached_graph_result(resolved_manifest.as_mut(), graph, &mut discard));
        let (overlay_dirty, overlay_fallback) = match overlay_decision {
            Some(Ok(paths)) if cached_result.is_some() => (paths, None),
            Some(Ok(_)) => (Vec::new(), Some(OverlayFallback::GraphKey)),
            Some(Err(reason)) => (Vec::new(), Some(reason)),
            None => (Vec::new(), None),
        };
        let state_from_manifest =
            !has_restored && (dirty_tracked_paths.is_empty() || !overlay_dirty.is_empty());
        phases.graph_cache_us = since_us(graph_cache_start);

        // Build the extension index for single-lookup resolution.
        let ext_index_start = Instant::now();
        let extension_index: FxHashMap<String, String> =
            resolve_extension_index(&file_set, resolved_manifest.as_ref(), !state_from_manifest);
        let extension_index_ms = ext_index_start.elapsed().as_millis() as u64;
        phases.extension_index_us = since_us(ext_index_start);

        if let Some(result) = cached_result {
            let total_ms = total_start.elapsed().as_millis() as u64;
            let total_us = since_us(total_start);
            let listing_ms = snapshot.listing_ms;
            let diff_ms = snapshot.diff_ms;
            discard.keep(resolved_manifest);
            discard.keep(cache_validator);
            return Ok(CachedBuildResult {
                result,
                root: self.root,
                snapshot,
                topology,
                file_set,
                extension_index,
                timing: CachedBuildTiming {
                    phases,
                    total_us,
                    total_ms,
                    listing_ms,
                    diff_ms,
                    topology_ms,
                    file_set_ms,
                    extension_index_ms,
                    cache_validator_ms,
                    pipeline_ms: 0,
                    cache_flush_ms: 0,
                    build: BuildTiming::default(),
                    parse_timing: ParseTimingProfile::default(),
                    cache_tier1_hits: 0,
                    cache_tier2_hits: 0,
                    cache_misses: 0,
                    cache_read_us: 0,
                    cache_write_us: 0,
                },
                flush_handle: None,
                discard,
                overlay_dirty,
                overlay_fallback,
                restored,
            });
        }

        // Build a map of git index file sizes so the parallel extraction phase
        // can skip oversized files without a stat syscall.
        let index_sizes_start = Instant::now();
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

        phases.index_sizes_us = since_us(index_sizes_start);

        // Load and invalidate the resolution cache.
        let resolution_cache_start = Instant::now();
        let pre_resolved = if has_restored {
            None
        } else {
            resolve_resolution_cache(
                resolved_manifest.as_ref(),
                &file_set,
                !dirty_tracked_paths.is_empty(),
                topology_changed,
            )
        };
        phases.resolution_cache_us = since_us(resolution_cache_start);

        let pipeline_input = PipelineInput {
            files: &snapshot.all_files,
            root: &self.root,
            topology: &topology,
            vfs,
            file_set: Some(&file_set),
            extension_index: Some(&extension_index),
            cache_validator: cache_validator.as_ref(),
            index_sizes: index_sizes.as_ref(),
            blob_cache: self
                .git_cache
                .as_ref()
                .map(|gc| gc.as_ref() as &dyn BlobCache),
            resolved_manifest: resolved_manifest.as_ref(),
            source_hash: versioned_source_hash,
        };

        // Extract manifest interner strings for seeding.
        let interner_seed_start = Instant::now();
        let tracked_path_deleted = dirty_tracked_paths
            .iter()
            .any(|path| !file_set.contains(path));
        let manifest_interner = resolved_manifest
            .as_ref()
            .filter(|_| !tracked_path_deleted && !has_restored)
            .and_then(|m| m.interner_strings.as_ref())
            .map(|strings| {
                let mut map = rustc_hash::FxHashMap::default();
                for (i, s) in strings.iter().enumerate() {
                    map.insert(s.clone(), soll_core::interner::InternId(i as u32));
                }
                soll_core::interner::Interner::from_parts(map, strings.clone())
            });

        phases.interner_seed_us = since_us(interner_seed_start);

        let pipeline_start = Instant::now();
        let (result, build_timing) = run_pipeline(
            &pipeline_input,
            self.registry,
            self.config.clone(),
            reducer_cache,
            pre_resolved,
            manifest_interner,
            pipeline,
        );
        let pipeline_ms = pipeline_start.elapsed().as_millis() as u64;
        let pipeline_total_us = since_us(pipeline_start);
        phases.facts_us = build_timing.facts_us;
        phases.base_graph_us = build_timing.base_graph_us;
        phases.pre_resolved_us = build_timing.pre_resolved_us;
        phases.reducers_us = build_timing.reducers_us;
        phases.assembly_us = build_timing.assembly_us;
        phases.pipeline_other_us = pipeline_total_us.saturating_sub(
            build_timing.facts_us
                + build_timing.base_graph_us
                + build_timing.pre_resolved_us
                + build_timing.reducers_us
                + build_timing.assembly_us,
        );

        // Phase 4: Flush the git-aware cache with OID snapshot, blobs, and manifest.
        let cache_flush_start = Instant::now();
        let flush_handle: Option<JoinHandle<()>> = None;
        if let Some(ref gc_ref) = self.git_cache {
            let blob_flush_start = Instant::now();
            gc_ref.flush().ok();
            phases.blob_flush_us = since_us(blob_flush_start);

            let tree_clean = (self.store_oid_snapshot || self.write_manifest) && {
                match snapshot.git_index.as_ref() {
                    Some(index) => {
                        let working_tree_start = Instant::now();
                        let scan = scan_working_tree_recorded(
                            index,
                            &self.root,
                            &gc_ref.racy_record_dir(),
                        );
                        phases.working_tree_us += since_us(working_tree_start);
                        let tree_clean_start = Instant::now();
                        let clean = gc_ref.working_tree_matches_commit(index, &scan);
                        phases.tree_clean_us = since_us(tree_clean_start);
                        clean
                    }
                    None => {
                        let tree_clean_start = Instant::now();
                        let clean = gc_ref.is_tree_clean();
                        phases.tree_clean_us = since_us(tree_clean_start);
                        clean
                    }
                }
            };

            // Write OID snapshot via GitCache (worktree-specific git-dir).
            let oid_snapshot_start = Instant::now();
            if self.store_oid_snapshot && tree_clean {
                let oid_pairs_for_git: Vec<(String, [u8; 20])> = snapshot
                    .git_index
                    .as_ref()
                    .map(|index| {
                        index
                            .oid_pairs()
                            .map(|(path, oid)| (path.to_owned(), *oid))
                            .collect()
                    })
                    .unwrap_or_default();
                if !oid_pairs_for_git.is_empty() {
                    let borrowed: Vec<(&str, &[u8; 20])> = oid_pairs_for_git
                        .iter()
                        .map(|(p, o)| (p.as_str(), o))
                        .collect();
                    gc_ref.store_oid_snapshot(&borrowed);
                }
            }
            phases.oid_snapshot_us = since_us(oid_snapshot_start);

            if self.write_manifest && tree_clean && !has_restored {
                let manifest_encode_start = Instant::now();
                // Build resolution cache entries for the manifest.
                let manifest_res_entries = build_resolution_cache_entries(
                    &build_timing.pipeline.resolution_entries,
                    &result,
                );

                // Build graph cache bytes for the manifest.
                let manifest_graph_bytes = {
                    let has_environment_error = result
                        .diagnostics
                        .diagnostics()
                        .iter()
                        .any(|diagnostic| diagnostic.code == ErrorCode::IoError);
                    if has_environment_error {
                        None
                    } else {
                        let mut gcd = graph_to_cached(&result.graph, &result.interner);
                        gcd.invalidation_key = graph_inv_key;
                        gcd.diagnostics = diagnostics_to_cached(&result.diagnostics);
                        postcard::to_allocvec(&gcd).ok()
                    }
                };

                // Build extension index entries for the manifest.
                let manifest_ext_index: Vec<(String, String)> = extension_index
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();

                // Serialize topology for the manifest.
                let manifest_topology_bytes = postcard::to_allocvec(&topology).ok();

                // Extract interner strings for the manifest.
                let manifest_interner_strings: Vec<String> = (0..result.interner.len())
                    .map(|i| {
                        result
                            .interner
                            .resolve(soll_core::interner::InternId(i as u32))
                            .to_owned()
                    })
                    .collect();

                phases.manifest_encode_us = since_us(manifest_encode_start);
                let manifest_write_start = Instant::now();
                gc_ref
                    .write_manifest(
                        &result.content_hashes,
                        &collector_fp,
                        ManifestWriteData {
                            config_hash,
                            resolutions: Some(manifest_res_entries),
                            graph_bytes: manifest_graph_bytes,
                            extension_index: Some(manifest_ext_index),
                            topology_bytes: manifest_topology_bytes,
                            interner_strings: Some(manifest_interner_strings),
                            resolution_stamp: Some(build_timing.resolution_stamp),
                        },
                    )
                    .ok();
                phases.manifest_write_us = since_us(manifest_write_start);
            }

            // Opportunistic age-based pruning (30-day retention).
            let prune_start = Instant::now();
            let _ = gc::prune_stale_manifests(
                gc_ref.manifests_dir(),
                gc_ref.packs_dir(),
                std::time::Duration::from_secs(30 * 24 * 3600),
            );
            phases.prune_us = since_us(prune_start);
        }
        let cache_flush_ms = cache_flush_start.elapsed().as_millis() as u64;

        let total_ms = total_start.elapsed().as_millis() as u64;
        let total_us = since_us(total_start);
        let parse_timing = result.parse_timing.clone();

        let listing_ms = snapshot.listing_ms;
        let diff_ms = snapshot.diff_ms;
        discard.keep(resolved_manifest);
        discard.keep(cache_validator);
        discard.keep(index_sizes);

        Ok(CachedBuildResult {
            result,
            root: self.root,
            snapshot,
            topology,
            file_set,
            extension_index,
            timing: CachedBuildTiming {
                phases,
                total_us,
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
            flush_handle,
            discard,
            overlay_dirty: Vec::new(),
            overlay_fallback,
            restored,
        })
    }
}

/// Finds the deleted paths among the changed paths and adds them to the file list.
///
/// A path is deleted when it is a candidate or a changed path of the snapshot
/// and the working tree has nothing at it. Each one joins `all_files` and
/// `all_files_relative` when the list does not hold it, and the result gives
/// its content at `revision`, or at the revision that
/// [`revision_of_deleted_paths`] chooses when `revision` is `None`.
fn restore_deleted_paths(
    root: &Path,
    snapshot: &mut SourceSnapshot,
    candidates: &[String],
    revision: Option<&str>,
) -> Vec<(String, Option<Vec<u8>>)> {
    let mut paths: std::collections::BTreeSet<String> = candidates
        .iter()
        .filter_map(|candidate| root_relative_candidate(candidate))
        .collect();
    for changed in snapshot.changed_files.iter().flatten() {
        if let Some(relative) = RootRelativePath::from_absolute(changed, root) {
            paths.insert(relative.as_str().to_owned());
        }
    }
    paths.retain(|path| std::fs::symlink_metadata(root.join(path)).is_err());
    if paths.is_empty() {
        return Vec::new();
    }
    let revision = revision.map_or_else(
        || revision_of_deleted_paths(root, &paths.iter().cloned().collect::<Vec<_>>()),
        str::to_owned,
    );
    let tree = RevisionTree::open(root, &revision);
    let listed: FxHashSet<String> = snapshot.all_files_relative.iter().cloned().collect();
    paths
        .into_iter()
        .map(|path| {
            if !listed.contains(&path) {
                snapshot.all_files.push(root.join(&path));
                snapshot.all_files_relative.push(path.clone());
            }
            let content = tree.as_ref().and_then(|tree| tree.blob(&path));
            (path, content)
        })
        .collect()
}

/// Returns the root-relative paths of `changed` that the graph does not know and that are gone from the working tree.
///
/// A path may be absolute or root-relative. `is_known` tells whether the graph
/// has a node for a root-relative path. The result is sorted and has no duplicate.
pub fn unknown_deleted_paths(
    root: &Path,
    changed: &[String],
    is_known: impl Fn(&str) -> bool,
) -> Vec<String> {
    let paths: std::collections::BTreeSet<String> = changed
        .iter()
        .filter_map(|path| {
            let path = Path::new(path);
            if path.is_absolute() {
                RootRelativePath::from_absolute(&soll_core::path::normalize_path(path), root)
                    .map(|relative| relative.as_str().to_owned())
            } else {
                root_relative_candidate(&path.to_string_lossy())
            }
        })
        .filter(|path| !is_known(path) && std::fs::symlink_metadata(root.join(path)).is_err())
        .collect();
    paths.into_iter().collect()
}

/// Chooses the revision that holds the last content of the most of `paths`.
///
/// The candidates are `HEAD` and the merge base with the default branch.
/// `HEAD` wins a tie. A path that the chosen revision lacks restores empty,
/// so every importer of it stays selected.
pub fn revision_of_deleted_paths(root: &Path, paths: &[String]) -> String {
    let count_in = |revision: &str| {
        RevisionTree::open(root, revision).map_or(0, |tree| {
            paths
                .iter()
                .filter(|path| tree.blob(path.as_str()).is_some())
                .count()
        })
    };
    let merge_base = GitSourceDiscovery::detect_default_branch(root)
        .ok()
        .and_then(|branch| GitSourceDiscovery::compute_merge_base(root, &branch).ok());
    match merge_base {
        Some(base) if count_in(&base) > count_in("HEAD") => base,
        _ => "HEAD".to_owned(),
    }
}

/// Reads the content of each of `paths` at `revision`. A path that the revision lacks has `None`.
pub fn restored_contents(
    root: &Path,
    paths: &[String],
    revision: &str,
) -> Vec<(String, Option<Vec<u8>>)> {
    let tree = RevisionTree::open(root, revision);
    paths
        .iter()
        .map(|path| {
            let content = tree.as_ref().and_then(|tree| tree.blob(path));
            (path.clone(), content)
        })
        .collect()
}

fn root_relative_candidate(candidate: &str) -> Option<String> {
    let trimmed = candidate.trim_start_matches("./");
    let clean = !trimmed.is_empty()
        && !trimmed.starts_with('/')
        && trimmed
            .split('/')
            .all(|part| !part.is_empty() && part != "..");
    clean.then(|| trimmed.to_owned())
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
/// When `pre_resolved` is `Some`, the surviving resolution cache entries are
/// passed to the pipeline builder so the resolve loop can skip the reducer
/// chain for already-resolved specifiers.
///
/// Returns `(result, build_timing)` where `build_timing` contains per-phase
/// and per-reducer breakdowns from the full facts pipeline.
fn run_pipeline(
    input: &PipelineInput<'_>,
    registry: Option<FactCollectorRegistry>,
    config: SollConfig,
    reducer_cache: &mut ReducerCache,
    pre_resolved: Option<StampedResolutions>,
    manifest_interner: Option<soll_core::interner::Interner>,
    pipeline: Pipeline,
) -> (GraphBuildResult, BuildTiming) {
    let mut builder = FactsPipelineBuilder::new()
        .with_config(config)
        .with_pipeline(pipeline);
    if let Some(registry) = registry {
        builder = builder.with_registry(registry);
    }
    // Seed the interner from the manifest's string table when available.
    if let Some(interner) = manifest_interner {
        builder = builder.with_base_interner(interner);
    }
    if let Some(resolutions) = pre_resolved {
        builder = builder.with_pre_resolved(resolutions);
    }
    builder.build(input, reducer_cache)
}

/// Builds a [`CacheValidator`] from the snapshot's git index and the stored OID snapshot.
///
/// Uses `GitCache::load_oid_snapshot` from the git-dir storage.
///
/// Returns `None` when:
/// - The snapshot has no git index (explicit files, or index parse failed)
/// - No cache is provided
/// - No stored OID snapshot is available
fn build_cache_validator(
    snapshot: &SourceSnapshot,
    git_cache: Option<&Arc<GitCache>>,
) -> Option<CacheValidator> {
    let git_index = snapshot.git_index.as_ref()?;
    let gc = git_cache?;
    let (stored_oids, snapshot_head) = gc.load_oid_snapshot_with_head()?;
    let mut validator = CacheValidator::new(git_index, &stored_oids);
    let head = gc.odb().resolve_ref("HEAD")?;
    if head != snapshot_head {
        let moved = gc.odb().diff_tree_paths(&snapshot_head, &head)?;
        validator.mark_changed(moved.iter().map(String::as_str));
    }
    Some(validator)
}

fn is_topology_manifest(path: &str) -> bool {
    path.ends_with("package.json") || path.ends_with("Cargo.toml")
}

/// Discovers the workspace packages of this run.
///
/// Returns `(topology, topology_changed)` where `topology_changed` is true
/// when the packages differ from the packages of the manifest.
fn resolve_topology(
    root: &Path,
    vfs: &dyn Vfs,
    snapshot: &SourceSnapshot,
    file_set: &FxHashSet<String>,
    manifest: Option<&ResolvedManifest>,
) -> (WorkspaceTopology, bool) {
    let topology =
        discover_topology_with_files(root, vfs, Some(&snapshot.all_files), Some(file_set));
    let topology_changed = manifest
        .and_then(|m| m.topology_bytes.as_deref())
        .is_some_and(|cached| !has_same_packages(&topology, cached));
    (topology, topology_changed)
}

fn has_same_packages(topology: &WorkspaceTopology, cached: &[u8]) -> bool {
    postcard::from_bytes::<WorkspaceTopology>(cached)
        .is_ok_and(|cached| sorted_packages(&cached) == sorted_packages(topology))
}

fn sorted_packages(topology: &WorkspaceTopology) -> Vec<&WorkspacePackage> {
    let mut packages: Vec<&WorkspacePackage> = topology.packages().iter().collect();
    packages.sort_by(|a, b| (&a.path, &a.name).cmp(&(&b.path, &b.name)));
    packages
}

/// Resolves the extension index from the manifest or full rebuild.
///
/// Priority:
/// 1. Manifest exact hit -> use extension_index entries directly
/// 2. Full rebuild
///
/// Ancestor hits are NOT eligible — we cannot distinguish file adds/removes
/// from edits using only `changed_since`, so the extension index is rebuilt.
fn resolve_extension_index(
    file_set: &FxHashSet<String>,
    manifest: Option<&ResolvedManifest>,
    dirty_tree: bool,
) -> FxHashMap<String, String> {
    // Manifest exact hit: use extension index directly.
    if let Some(m) = manifest {
        if m.changed_since.is_none() && !dirty_tree {
            if let Some(ref entries) = m.extension_index {
                return entries.iter().cloned().collect();
            }
        }
    }

    // Full rebuild.
    build_extension_index(file_set)
}

/// Resolves the resolution cache from the manifest.
///
/// The entries are additionally discarded in the pipeline unless the manifest's
/// resolution stamp equals the stamp of the current resolution inputs.
///
/// Priority:
/// 1. Manifest exact hit -> use all resolution entries without invalidation, unless the
///    workspace packages changed: then drop the topology-dependent entries
/// 2. Manifest ancestor hit -> apply per-scope invalidation using changed_since.
///    A file-local or topology-dependent entry also needs a target that is
///    still in `file_set`: a commit can move or delete the target without a
///    change in the directory of the importer.
///
/// Returns `None` on cold start (no manifest or key mismatch).
fn resolve_resolution_cache(
    manifest: Option<&ResolvedManifest>,
    file_set: &FxHashSet<String>,
    dirty_tree: bool,
    topology_changed: bool,
) -> Option<StampedResolutions> {
    let entries = surviving_resolution_entries(manifest, file_set, dirty_tree, topology_changed)?;
    Some(StampedResolutions {
        stamp: manifest.and_then(|m| m.resolution_stamp),
        entries,
    })
}

fn surviving_resolution_entries(
    manifest: Option<&ResolvedManifest>,
    file_set: &FxHashSet<String>,
    dirty_tree: bool,
    topology_changed: bool,
) -> Option<Vec<ResolutionCacheEntry>> {
    let m = manifest?;
    let entries = m.resolutions.as_ref()?;

    if m.changed_since.is_none() {
        if dirty_tree || topology_changed {
            return Some(
                entries
                    .iter()
                    .filter(|entry| {
                        let target = entry.resolution.resolved_path.as_str();
                        let stale = topology_changed
                            && matches!(
                                entry.resolution.scope,
                                CachedCacheScope::TopologyDependent
                            );
                        !stale && (target.is_empty() || file_set.contains(target))
                    })
                    .cloned()
                    .collect(),
            );
        }
        return Some(entries.clone());
    }

    // Ancestor hit: apply per-scope invalidation using changed_since.
    if let Some(ref changed_since) = m.changed_since {
        let has_changes = !changed_since.is_empty();
        let manifest_changed =
            topology_changed || changed_since.iter().any(|p| is_topology_manifest(p));

        let changed_dirs: FxHashSet<&str> = changed_since
            .iter()
            .map(|changed_file| directory_of(changed_file))
            .collect();

        let surviving: Vec<ResolutionCacheEntry> = entries
            .iter()
            .filter(|entry| {
                let mut key_parts = entry.key.split('\0');
                let from_dir = key_parts.next().unwrap_or("");
                let specifier = key_parts.next().unwrap_or("");
                let target = entry.resolution.resolved_path.as_str();
                let target_is_discovered = target.is_empty() || file_set.contains(target);
                match entry.resolution.scope {
                    CachedCacheScope::Core | CachedCacheScope::FileLocal => {
                        target_is_discovered
                            && !changed_dirs.contains(from_dir)
                            && !relative_candidate_directory_changed(
                                from_dir,
                                specifier,
                                target,
                                &changed_dirs,
                            )
                    }
                    CachedCacheScope::TopologyDependent => {
                        target_is_discovered && !manifest_changed
                    }
                    CachedCacheScope::Global => !has_changes,
                }
            })
            .cloned()
            .collect();

        return Some(surviving);
    }

    None
}

fn relative_candidate_directory_changed(
    from_dir: &str,
    specifier: &str,
    target: &str,
    changed_dirs: &FxHashSet<&str>,
) -> bool {
    let specifier = strip_vite_query(specifier);
    is_relative_specifier(specifier)
        && (changed_dirs.contains(directory_of(target))
            || changed_dirs.contains(file_candidate_directory(from_dir, specifier).as_str()))
}

fn directory_of(path: &str) -> &str {
    path.rfind('/').map_or("", |separator| &path[..separator])
}

fn file_candidate_directory(from_dir: &str, specifier: &str) -> String {
    let mut segments: Vec<&str> = from_dir
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    for segment in specifier.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            name => segments.push(name),
        }
    }
    segments.pop();
    segments.join("/")
}

fn dirty_tracked_paths_of(
    index: &GitIndex,
    scan: &WorkingTreeScan,
    git_cache: &GitCache,
) -> FxHashSet<String> {
    let mut dirty: FxHashSet<String> = scan
        .mismatched_paths(index)
        .map(|path| String::from_utf8_lossy(path.as_slice()).into_owned())
        .collect();
    match git_cache.index_paths_differing_from_head(index) {
        Some(staged) => dirty.extend(staged),
        None => dirty.extend(
            index
                .entries()
                .iter()
                .map(|entry| String::from_utf8_lossy(entry.path.as_slice()).into_owned()),
        ),
    }
    dirty
}

fn overlay_dirty_paths(
    root: &Path,
    file_set: &FxHashSet<String>,
    collectors: &FactCollectorRegistry,
    dirty: &FxHashSet<String>,
    seeds: &FxHashSet<String>,
    manifest: Option<&ResolvedManifest>,
    validator: Option<&CacheValidator>,
) -> Result<Vec<String>, OverlayFallback> {
    if !dirty.iter().all(|path| seeds.contains(path)) {
        return Err(OverlayFallback::DirtyOutsideChanged);
    }
    manifest
        .filter(|m| m.changed_since.is_none() && m.graph_bytes.is_some())
        .ok_or(OverlayFallback::NoCachedGraph)?;
    if !validator.is_some_and(|v| v.oid_changes_within(dirty)) {
        return Err(OverlayFallback::OidSnapshot);
    }
    let mut paths: Vec<String> = dirty.iter().cloned().collect();
    paths.sort();
    match paths
        .iter()
        .find_map(|path| overlay_edit_blocker(root, file_set, collectors, path))
    {
        Some(reason) => Err(reason),
        None => Ok(paths),
    }
}

fn cached_graph_file(
    manifest: Option<&ResolvedManifest>,
    invalidation_key: [u8; 8],
) -> Option<GraphCacheFile> {
    let manifest = manifest.filter(|manifest| manifest.changed_since.is_none())?;
    let graph_cache: GraphCacheFile = postcard::from_bytes(manifest.graph_bytes.as_ref()?).ok()?;
    (graph_cache.invalidation_key == invalidation_key).then_some(graph_cache)
}

fn has_config_node(
    graph_cache: &GraphCacheFile,
    paths: &[String],
    collectors: &FactCollectorRegistry,
) -> bool {
    let cross_file_keys = collectors.cross_file_annotation_keys();
    let dirty: FxHashSet<&str> = paths.iter().map(String::as_str).collect();
    graph_cache
        .nodes
        .iter()
        .filter(|node| dirty.contains(node.path.as_str()))
        .any(|node| {
            node.annotations
                .iter()
                .any(|annotation| cross_file_keys.contains(annotation.key.as_str()))
        })
}

fn cached_graph_result(
    manifest: Option<&mut ResolvedManifest>,
    graph_cache: GraphCacheFile,
    discard: &mut Discard,
) -> Option<GraphBuildResult> {
    let manifest = manifest.filter(|manifest| manifest.changed_since.is_none())?;
    let diagnostics = diagnostics_from_cached(&graph_cache.diagnostics)?;
    let (graph, interner) = graph_from_cached(&graph_cache);
    let content_hashes = std::mem::take(&mut manifest.entries);
    discard.keep(graph_cache);
    Some(GraphBuildResult {
        graph,
        parsed_files: HashMap::new(),
        diagnostics,
        interner,
        parse_timing: ParseTimingProfile::default(),
        content_hashes,
    })
}

/// Computes the invalidation key for the graph cache.
///
/// The key is an xxHash3-64 digest of the HEAD revision (or a zero byte as
/// fallback), the order-independent file set hash, the config hash, the
/// facts extraction version, the hash of each plugin snapshot that an enabled
/// reducer reads, and optionally the soll source hash. Using `order_independent_hash` avoids
/// the O(n log n) sort and Vec allocation of the previous approach.
fn graph_invalidation_key(
    file_set: &FxHashSet<String>,
    config: &SollConfig,
    pipeline: &Pipeline,
    head_rev: Option<&str>,
    source_hash: Option<&str>,
    root: &Path,
) -> [u8; 8] {
    let mut input = Vec::new();
    if let Some(rev) = head_rev {
        input.extend_from_slice(rev.as_bytes());
    }
    input.push(0);
    input.extend_from_slice(&order_independent_hash(file_set));
    input.extend_from_slice(&config.content_hash().to_le_bytes());
    input.extend_from_slice(&FACTS_EXTRACTION_VERSION.to_le_bytes());
    // Include soll's own source hash so that upgrading soll invalidates
    // the graph cache. Opt out via `[cache] source-versioned = false`
    // in soll.toml.
    if config.cache.source_versioned {
        if let Some(hash) = source_hash {
            input.extend_from_slice(hash.as_bytes());
        }
    }
    for name in pipeline.input_snapshots() {
        input.extend_from_slice(name.as_bytes());
        match read_snapshot_bytes(root, name) {
            Ok(Some(bytes)) => {
                input.push(1);
                input.extend_from_slice(&xxh3_64(&bytes).to_le_bytes());
            }
            Ok(None) => input.push(0),
            Err(_) => input.push(2),
        }
    }
    xxh3_64(&input).to_le_bytes()
}

fn manifest_config_hash(config: &SollConfig, source_hash: Option<&str>) -> u64 {
    let mut input = config.content_hash().to_le_bytes().to_vec();
    input.extend_from_slice(&FACTS_EXTRACTION_VERSION.to_le_bytes());
    if let Some(source_hash) = source_hash.filter(|_| config.cache.source_versioned) {
        input.extend_from_slice(source_hash.as_bytes());
    }
    xxh3_64(&input)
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

/// Converts pipeline resolution entries to the persistent cache format.
///
/// Resolves [`FileId`] handles back to root-relative path strings via the
/// interner so the cache file is self-contained across runs where the
/// interner is rebuilt from scratch. An unresolved specifier is not saved:
/// a later commit can add its file, so each run asks the reducers again.
fn build_resolution_cache_entries(
    entries: &[(String, SpecifierResolution, String, CacheScope)],
    result: &GraphBuildResult,
) -> Vec<ResolutionCacheEntry> {
    entries
        .iter()
        .filter_map(|(key, resolution, reducer_name, scope)| {
            let (resolved_path, is_external, external_package) = match resolution {
                SpecifierResolution::Resolved { file_id } => {
                    let path = file_id.resolve(&result.interner).to_owned();
                    (path, false, String::new())
                }
                SpecifierResolution::External { package_name } => {
                    (String::new(), true, package_name.clone())
                }
                SpecifierResolution::Unresolved | SpecifierResolution::Skip => return None,
            };
            Some(ResolutionCacheEntry {
                key: key.clone(),
                resolution: CachedResolution {
                    resolved_path,
                    reducer_name: reducer_name.clone(),
                    is_external,
                    external_package,
                    scope: match scope {
                        CacheScope::FileLocal => CachedCacheScope::FileLocal,
                        CacheScope::TopologyDependent => CachedCacheScope::TopologyDependent,
                        CacheScope::Global => CachedCacheScope::Global,
                    },
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod key_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved_entry(
        from_dir: &str,
        specifier: &str,
        target: &str,
        scope: CachedCacheScope,
    ) -> ResolutionCacheEntry {
        ResolutionCacheEntry {
            key: format!("{from_dir}\0{specifier}"),
            resolution: CachedResolution {
                resolved_path: target.to_owned(),
                reducer_name: "test".to_owned(),
                is_external: false,
                external_package: String::new(),
                scope,
            },
        }
    }

    fn external_entry(
        from_dir: &str,
        specifier: &str,
        package: &str,
        scope: CachedCacheScope,
    ) -> ResolutionCacheEntry {
        ResolutionCacheEntry {
            key: format!("{from_dir}\0{specifier}"),
            resolution: CachedResolution {
                resolved_path: String::new(),
                reducer_name: "test".to_owned(),
                is_external: true,
                external_package: package.to_owned(),
                scope,
            },
        }
    }

    fn manifest(
        resolutions: Option<Vec<ResolutionCacheEntry>>,
        changed_since: Option<&[&str]>,
    ) -> ResolvedManifest {
        ResolvedManifest {
            commit: [0; 20],
            changed_since: changed_since
                .map(|paths| paths.iter().map(|path| (*path).to_owned()).collect()),
            entries: Vec::new(),
            collector_fingerprint: [0; 8],
            config_hash: 0,
            resolutions,
            graph_bytes: None,
            extension_index: None,
            topology_bytes: None,
            interner_strings: None,
            resolution_stamp: None,
        }
    }

    fn file_set(paths: &[&str]) -> FxHashSet<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    #[test]
    fn changed_composer_manifest_replaces_the_cached_package() {
        let dir = tempfile::tempdir().expect("temp directory");
        std::fs::write(dir.path().join("composer.json"), r#"{"name":"acme/new"}"#)
            .expect("write composer.json");
        let cached = WorkspaceTopology::new(
            dir.path().to_path_buf(),
            vec![soll_core::workspace::WorkspacePackage {
                name: "acme/old".to_owned(),
                path: PathBuf::from("."),
                main_entry: None,
                source_entry: None,
            }],
        );
        let mut resolved = manifest(None, Some(&["composer.json"]));
        resolved.topology_bytes = Some(postcard::to_allocvec(&cached).expect("serialize"));
        let snapshot = SourceSnapshot {
            all_files: Vec::new(),
            all_files_relative: Vec::new(),
            changed_files: None,
            listing_ms: 0,
            diff_ms: 0,
            git_index: None,
        };

        let (topology, _) = resolve_topology(
            dir.path(),
            &soll_core::vfs::OsFs,
            &snapshot,
            &FxHashSet::default(),
            Some(&resolved),
        );

        let names: Vec<&str> = topology
            .packages()
            .iter()
            .map(|package| package.name.as_str())
            .collect();
        assert_eq!(names, ["acme/new"]);
    }

    fn ancestor_survivors(
        entries: &[ResolutionCacheEntry],
        changed: &[&str],
        files: &[&str],
    ) -> Vec<ResolutionCacheEntry> {
        let manifest = manifest(Some(entries.to_vec()), Some(changed));
        surviving_resolution_entries(Some(&manifest), &file_set(files), false, false)
            .expect("an ancestor manifest with resolutions yields entries")
    }

    #[test]
    fn file_local_entry_is_dropped_when_its_target_left_the_file_set() {
        let entry = resolved_entry("app", "./gone", "app/gone.ts", CachedCacheScope::FileLocal);

        let survivors = ancestor_survivors(&[entry], &["docs/guide.md"], &[]);

        assert!(survivors.is_empty());
    }

    #[test]
    fn file_local_entry_stays_when_its_target_is_in_the_file_set() {
        let entry = resolved_entry("app", "./gone", "app/gone.ts", CachedCacheScope::FileLocal);

        let survivors = ancestor_survivors(
            std::slice::from_ref(&entry),
            &["docs/guide.md"],
            &["app/gone.ts"],
        );

        assert_eq!(survivors, [entry]);
    }

    #[test]
    fn core_entry_is_dropped_when_its_target_left_the_file_set() {
        let entry = resolved_entry("app", "./gone", "app/gone.ts", CachedCacheScope::Core);

        let survivors = ancestor_survivors(&[entry], &["docs/guide.md"], &[]);

        assert!(survivors.is_empty());
    }

    #[test]
    fn topology_dependent_entry_is_dropped_when_its_target_left_the_file_set() {
        let entry = resolved_entry(
            "app",
            "@lib/util",
            "lib/util/index.ts",
            CachedCacheScope::TopologyDependent,
        );

        let survivors = ancestor_survivors(&[entry], &["docs/guide.md"], &[]);

        assert!(survivors.is_empty());
    }

    #[test]
    fn external_entry_stays_without_a_target_in_the_file_set() {
        let entry = external_entry("app", "react", "react", CachedCacheScope::FileLocal);

        let survivors = ancestor_survivors(std::slice::from_ref(&entry), &["docs/guide.md"], &[]);

        assert_eq!(survivors, [entry]);
    }

    #[test]
    fn relative_entry_is_dropped_when_the_parent_directory_of_the_import_path_changed() {
        let entry = resolved_entry(
            "app",
            "../lib/util",
            "lib/util/index.ts",
            CachedCacheScope::FileLocal,
        );

        let survivors = ancestor_survivors(&[entry], &["lib/util.ts"], &["lib/util/index.ts"]);

        assert!(survivors.is_empty());
    }

    #[test]
    fn relative_entry_is_dropped_when_the_directory_of_its_target_changed() {
        let entry = resolved_entry(
            "",
            "./sub/x",
            "sub/x/index.tsx",
            CachedCacheScope::FileLocal,
        );

        let survivors = ancestor_survivors(&[entry], &["sub/x/index.ts"], &["sub/x/index.tsx"]);

        assert!(survivors.is_empty());
    }

    #[test]
    fn relative_entry_stays_when_only_an_unrelated_directory_changed() {
        let parent_case = resolved_entry(
            "app",
            "../lib/util",
            "lib/util/index.ts",
            CachedCacheScope::FileLocal,
        );
        let target_case = resolved_entry(
            "",
            "./sub/x",
            "sub/x/index.tsx",
            CachedCacheScope::FileLocal,
        );

        let survivors = ancestor_survivors(
            &[parent_case.clone(), target_case.clone()],
            &["docs/guide.md"],
            &["lib/util/index.ts", "sub/x/index.tsx"],
        );

        assert_eq!(survivors, [parent_case, target_case]);
    }

    #[test]
    fn bare_specifier_entry_stays_when_the_directory_of_its_target_changed() {
        let entry = resolved_entry(
            "app",
            "@lib/util",
            "lib/util/index.ts",
            CachedCacheScope::FileLocal,
        );

        let survivors = ancestor_survivors(
            std::slice::from_ref(&entry),
            &["lib/util/other.ts"],
            &["lib/util/index.ts"],
        );

        assert_eq!(survivors, [entry]);
    }

    #[test]
    fn file_local_entry_is_dropped_when_the_importer_directory_changed() {
        let entry = resolved_entry(
            "app",
            "@lib/util",
            "lib/util/index.ts",
            CachedCacheScope::FileLocal,
        );

        let survivors = ancestor_survivors(&[entry], &["app/main.ts"], &["lib/util/index.ts"]);

        assert!(survivors.is_empty());
    }

    #[test]
    fn topology_dependent_entry_is_dropped_when_a_package_json_changed() {
        let entry = resolved_entry(
            "app",
            "@lib/util",
            "lib/util/index.ts",
            CachedCacheScope::TopologyDependent,
        );

        let survivors = ancestor_survivors(
            &[entry],
            &["packages/a/package.json"],
            &["lib/util/index.ts"],
        );

        assert!(survivors.is_empty());
    }

    #[test]
    fn topology_dependent_entry_stays_when_only_source_files_changed() {
        let entry = resolved_entry(
            "app",
            "@lib/util",
            "lib/util/index.ts",
            CachedCacheScope::TopologyDependent,
        );

        let survivors = ancestor_survivors(
            std::slice::from_ref(&entry),
            &["app/main.ts", "lib/util/index.ts"],
            &["lib/util/index.ts"],
        );

        assert_eq!(survivors, [entry]);
    }

    #[test]
    fn global_entry_is_dropped_when_any_file_changed() {
        let entry = resolved_entry(
            "app",
            "virtual:routes",
            "app/routes.ts",
            CachedCacheScope::Global,
        );

        let survivors = ancestor_survivors(&[entry], &["docs/guide.md"], &["app/routes.ts"]);

        assert!(survivors.is_empty());
    }

    #[test]
    fn global_entry_stays_when_nothing_changed() {
        let entry = resolved_entry(
            "app",
            "virtual:routes",
            "app/routes.ts",
            CachedCacheScope::Global,
        );

        let survivors = ancestor_survivors(std::slice::from_ref(&entry), &[], &["app/routes.ts"]);

        assert_eq!(survivors, [entry]);
    }

    #[test]
    fn exact_hit_on_a_clean_tree_keeps_every_entry_without_checking_the_file_set() {
        let entries = vec![
            resolved_entry("app", "./gone", "app/gone.ts", CachedCacheScope::FileLocal),
            resolved_entry(
                "app",
                "virtual:routes",
                "app/routes.ts",
                CachedCacheScope::Global,
            ),
        ];
        let manifest = manifest(Some(entries.clone()), None);

        let survivors = surviving_resolution_entries(Some(&manifest), &file_set(&[]), false, false);

        assert_eq!(survivors, Some(entries));
    }

    #[test]
    fn exact_hit_on_a_dirty_tree_drops_an_entry_whose_target_left_the_file_set() {
        let gone = resolved_entry("app", "./gone", "app/gone.ts", CachedCacheScope::FileLocal);
        let kept = resolved_entry("app", "./kept", "app/kept.ts", CachedCacheScope::FileLocal);
        let external = external_entry("app", "react", "react", CachedCacheScope::FileLocal);
        let manifest = manifest(Some(vec![gone, kept.clone(), external.clone()]), None);

        let survivors =
            surviving_resolution_entries(Some(&manifest), &file_set(&["app/kept.ts"]), true, false);

        assert_eq!(survivors, Some(vec![kept, external]));
    }

    #[test]
    fn relative_entry_with_a_vite_query_is_dropped_when_the_candidate_directory_changed() {
        let entry = resolved_entry("app", "./?raw", "app/index.ts", CachedCacheScope::FileLocal);

        let survivors = ancestor_survivors(&[entry], &["root.ts"], &["app/index.ts"]);

        assert!(survivors.is_empty());
    }

    #[test]
    fn no_entries_come_back_without_a_manifest_or_without_resolutions() {
        let without_resolutions = manifest(None, Some(&[]));

        assert_eq!(
            surviving_resolution_entries(None, &file_set(&[]), false, false),
            None
        );
        assert_eq!(
            surviving_resolution_entries(Some(&without_resolutions), &file_set(&[]), false, false),
            None
        );
    }
}
