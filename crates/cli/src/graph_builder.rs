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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use rustc_hash::{FxHashMap, FxHashSet};
use xxhash_rust::xxh3::xxh3_64;

use filescope_core::config::FilescopeConfig;
use filescope_core::vfs::Vfs;
use filescope_core::DiagnosticBag;
use filescope_discovery::types::{DiscoveryMode, SourceSnapshot};
use filescope_discovery::{DiscoveryOptions, ExplicitSources, GitSourceDiscovery, SourceDiscovery};
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_git_index::CacheValidator;
use filescope_graph::facts_pipeline::{
    BuildTiming, FactsPipelineBuilder, GraphBuildResult, ParseTimingProfile, PipelineInput,
};
use filescope_graph::graph_cache::{graph_from_cached, graph_to_cached};
use filescope_graph::reducer::cache::ReducerCache;
use filescope_graph::reducer::pipeline::PipelineAttribution;
use filescope_graph::reducer::types::{CacheScope, SpecifierResolution};
use filescope_resolver::composite_discovery::discover_topology_with_files;
use filescope_resolver::extension_probing::build_extension_index;

use crate::file_set_hash::order_independent_hash;
use filescope_store::traits::FactsCache;
use filescope_store::types::{
    CachedCacheScope, CachedResolution, ExtensionIndexCacheFile, ResolutionCacheEntry,
    ResolutionCacheFile, TopologyCacheFile,
};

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
    // On a warm run with an unchanged file set + unchanged package.json contents,
    // load from the persisted topology cache to skip the ~107ms discovery entirely.
    let topology_start = Instant::now();
    let topo_inv_key = topology_invalidation_key(&file_set, opts.cache.as_ref());
    let (topology, topology_changed) = if let Some(ref cache) = opts.cache {
        if let Some(cached) = cache.load_topology_cache() {
            if cached.invalidation_key == topo_inv_key {
                // Cache hit — use the persisted topology, skip discovery.
                (cached.topology, false)
            } else {
                // Invalidation key mismatch — rediscover and store new cache.
                let topo = discover_topology_with_files(
                    root,
                    opts.vfs,
                    Some(&snapshot.all_files),
                    Some(&file_set),
                );
                cache.store_topology_cache(&TopologyCacheFile {
                    invalidation_key: topo_inv_key,
                    topology: topo.clone(),
                });
                (topo, true)
            }
        } else {
            // No cached file — discover and store for next run.
            let topo = discover_topology_with_files(
                root,
                opts.vfs,
                Some(&snapshot.all_files),
                Some(&file_set),
            );
            cache.store_topology_cache(&TopologyCacheFile {
                invalidation_key: topo_inv_key,
                topology: topo.clone(),
            });
            (topo, true)
        }
    } else {
        (
            discover_topology_with_files(
                root,
                opts.vfs,
                Some(&snapshot.all_files),
                Some(&file_set),
            ),
            true,
        )
    };
    let topology_ms = topology_start.elapsed().as_millis() as u64;

    // Phase 3.5: Build CacheValidator from the git index + stored OID snapshot.
    // Files that pass both the OID check and filesystem stat check can use
    // the fast tier-1 path-only cache lookup (no VFS read, no hashing).
    let cache_validator_start = Instant::now();
    let cache_validator = build_cache_validator(&snapshot, &opts.cache);
    let cache_validator_ms = cache_validator_start.elapsed().as_millis() as u64;

    // Build the extension index for single-lookup resolution (replaces
    // up to 5 hash probes per specifier with 1). On a warm run with an
    // unchanged file set, load from the persisted ext-index cache to skip
    // the ~59ms rebuild entirely.
    let ext_index_start = Instant::now();
    let ext_index_key = order_independent_hash(&file_set);
    let extension_index: FxHashMap<String, String> = if let Some(ref cache) = opts.cache {
        if let Some(cached) = cache.load_extension_index_cache() {
            if cached.invalidation_key == ext_index_key {
                // Cache hit — deserialize entries into an FxHashMap.
                cached.entries.into_iter().collect()
            } else {
                // Invalidation key mismatch — rebuild and store the new index.
                let idx = build_extension_index(&file_set);
                cache.store_extension_index_cache(&ExtensionIndexCacheFile {
                    invalidation_key: ext_index_key,
                    entries: idx.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                });
                idx
            }
        } else {
            // No cached file — build and store for next run.
            let idx = build_extension_index(&file_set);
            cache.store_extension_index_cache(&ExtensionIndexCacheFile {
                invalidation_key: ext_index_key,
                entries: idx.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            });
            idx
        }
    } else {
        build_extension_index(&file_set)
    };
    let extension_index_ms = ext_index_start.elapsed().as_millis() as u64;

    // Resolve HEAD revision once — used for both the graph invalidation key
    // and the cache flush at the end. Moved before the graph cache check so
    // the same value is available in both the hit and miss paths.
    let head_rev = resolve_head_rev(root);

    // Check graph cache eligibility using a two-stage approach.
    //
    // Stage 1 (O(1)): `has_oid_changes()` tests whether any file's git index
    // OID differs from the stored snapshot.  When no OIDs changed, the graph
    // cache is guaranteed valid — no uncommitted edits can be present because
    // git did not record any staged changes.  Skip `changed_file_set` entirely
    // and go straight to the cache key check.
    //
    // Stage 2 (O(n) stat walk): If OID changes exist, compute the full
    // `changed_file_set` to find the exact set of modified files, then verify
    // each one's content hash against the facts cache.  Only when every changed
    // file's content hash matches (tier-2 hit) is the graph still valid.
    let graph_inv_key = graph_invalidation_key(&file_set, &opts.config, head_rev.as_deref());

    // O(1) OID check — true when at least one git index OID changed.
    let has_oid_changes = cache_validator.as_ref().is_none_or(|v| v.has_oid_changes());

    if !has_oid_changes {
        // Fast path: no OID changes — graph cache is eligible without stat work.
        if let Some(ref cache) = opts.cache {
            if let Some(graph_cache) = cache.load_graph_cache() {
                if graph_cache.invalidation_key == graph_inv_key {
                    // Graph cache hit — deserialize graph, skip full pipeline.
                    let (graph, interner) = graph_from_cached(&graph_cache);

                    // Build a minimal GraphBuildResult with empty parsed_files and diagnostics.
                    let result = GraphBuildResult {
                        graph,
                        parsed_files: HashMap::new(),
                        diagnostics: DiagnosticBag::new(),
                        interner,
                        parse_timing: ParseTimingProfile::default(),
                    };

                    // Build minimal timing indicating cache hit.
                    let total_ms = total_start.elapsed().as_millis() as u64;
                    let listing_ms = snapshot.listing_ms;
                    let diff_ms = snapshot.diff_ms;

                    return Ok(GraphInput {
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
                    });
                }
            }
        }
    }

    // Slow path: OID changes exist (or no validator) — compute the full
    // changed_file_set for resolution cache invalidation and, if a graph cache
    // exists, content-hash verification.
    //
    // When `has_oid_changes` is false we already returned above (cache hit) or
    // fell through because no cache was configured; in either case `changed_files`
    // is empty and the resolution cache invalidation below is a no-op.
    let changed_files = if has_oid_changes {
        let files = changed_file_set(&snapshot.all_files, root, cache_validator.as_ref());

        // For each stat-changed file, check if its content hash still matches
        // what the facts cache has stored.  If so, the file's parse result is
        // identical and the graph edges built from it would be the same.
        let graph_cache_eligible = if let Some(ref cache) = opts.cache {
            files.iter().all(|path| {
                let abs = root.join(path);
                let hash = match opts.vfs.read(&abs) {
                    Ok(content) => filescope_facts::types::ContentHash::from_bytes(&content),
                    Err(_) => return false,
                };
                cache.get_by_content(path, &hash.0).is_some()
            })
        } else {
            false
        };

        if graph_cache_eligible {
            if let Some(ref cache) = opts.cache {
                if let Some(graph_cache) = cache.load_graph_cache() {
                    if graph_cache.invalidation_key == graph_inv_key {
                        // Graph cache hit after content-hash verification — skip pipeline.
                        let (graph, interner) = graph_from_cached(&graph_cache);

                        let result = GraphBuildResult {
                            graph,
                            parsed_files: HashMap::new(),
                            diagnostics: DiagnosticBag::new(),
                            interner,
                            parse_timing: ParseTimingProfile::default(),
                        };

                        let total_ms = total_start.elapsed().as_millis() as u64;
                        let listing_ms = snapshot.listing_ms;
                        let diff_ms = snapshot.diff_ms;

                        return Ok(GraphInput {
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
                        });
                    }
                }
            }
        }

        files
    } else {
        // No OID changes and no cache configured — treat as no changed files.
        FxHashSet::default()
    };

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

    // Compute the resolution cache invalidation key once — reused for both
    // load (pre-populate) and store (persist) of the resolution cache.
    let res_inv_key = resolution_invalidation_key(&file_set, &opts.config);

    // Load and invalidate the resolution cache so the resolve loop can skip
    // the reducer chain for specifiers that were already resolved in a prior run.
    let pre_resolved = load_and_invalidate_resolution_cache(
        &opts.cache,
        &res_inv_key,
        &changed_files,
        topology_changed,
    );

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
        pre_resolved,
    );
    let pipeline_ms = pipeline_start.elapsed().as_millis() as u64;

    // Phase 4: Flush the cache with OID snapshot from the git index.
    //
    // All CPU-bound work (graph serialisation, resolution entry building) is
    // done here on the main thread. Only the I/O — store_* calls and flush() —
    // is deferred to a background thread so the caller receives `GraphInput`
    // without waiting for disk writes to complete.
    let cache_flush_start = Instant::now();
    let flush_handle = if let Some(c) = opts.cache.clone() {
        // Collect OID pairs as owned data before spawning so the background
        // thread does not borrow the git index across the thread boundary.
        let oid_pairs: Vec<(String, [u8; 20])> = snapshot
            .git_index
            .as_ref()
            .map(|index| {
                index
                    .oid_pairs()
                    .map(|(path, oid)| (path.to_owned(), *oid))
                    .collect()
            })
            .unwrap_or_default();

        // Persist the resolution cache produced by this run's resolve loop.
        // build_resolution_cache_entries is CPU-bound (string interning lookups),
        // so it runs on the main thread before the spawn.
        let res_entries =
            build_resolution_cache_entries(&build_timing.pipeline.resolution_entries, &result);
        let res_inv_key_owned = res_inv_key;

        // graph_to_cached is CPU-bound (graph traversal + serialisation), so
        // it also runs on the main thread. Only persist when the working tree
        // is clean — a dirty tree means uncommitted edits are included and the
        // cache would be invalidated on the very next run anyway.
        let skip_graph_write = cache_validator
            .as_ref()
            .is_some_and(|v| v.has_oid_changes());
        let graph_cache_data = if skip_graph_write {
            None
        } else {
            let mut gcd = graph_to_cached(&result.graph, &result.interner);
            gcd.invalidation_key = graph_inv_key;
            Some(gcd)
        };

        let head_rev_owned = head_rev.clone();

        // Spawn a background thread for all I/O. The thread owns all data it
        // needs; the main thread returns immediately after the spawn. Caching
        // is best-effort — if the process exits before flush completes the
        // next run simply starts cold.
        let flush_handle = std::thread::spawn(move || {
            // Store OID snapshot so the next run can build a CacheValidator
            // without re-reading the HEAD tree.
            if !oid_pairs.is_empty() {
                let borrowed: Vec<(&str, &[u8; 20])> =
                    oid_pairs.iter().map(|(p, o)| (p.as_str(), o)).collect();
                c.store_oid_snapshot(&borrowed);
            }

            // Store resolution cache.
            c.store_resolution_cache(&ResolutionCacheFile {
                invalidation_key: res_inv_key_owned,
                entries: res_entries,
            });

            // Store graph cache when the working tree was clean.
            if let Some(gcd) = graph_cache_data {
                c.store_graph_cache(&gcd);
            }

            c.flush(head_rev_owned.as_deref());
        });
        Some(flush_handle)
    } else {
        None
    };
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
        flush_handle,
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
    cache: Option<Arc<dyn FactsCache>>,
) -> Result<(GraphBuildResult, PipelineAttribution), String> {
    let snapshot = discover_sources(root, None, None, DiscoveryMode::Auto)?;

    // Build file_set before topology so entry-point probing uses O(1) set
    // lookups instead of VFS is_file() calls. Use pre-computed root-relative
    // paths from the snapshot instead of re-deriving them.
    let file_set: FxHashSet<String> = snapshot.all_files_relative.iter().cloned().collect();

    let topology =
        discover_topology_with_files(root, vfs, Some(&snapshot.all_files), Some(&file_set));

    let extension_index = build_extension_index(&file_set);

    // Use the facts cache for parse avoidance (tier-1/tier-2) — parsed
    // imports are identical whether cached or fresh, so attribution is
    // unaffected. We intentionally skip the *resolution* cache and *graph*
    // cache so the full reducer chain runs and records attribution.
    let cache_validator = build_cache_validator(&snapshot, &cache);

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
        vfs,
        file_set: Some(&file_set),
        extension_index: Some(&extension_index),
        cache_validator: cache_validator.as_ref(),
        index_sizes: index_sizes.as_ref(),
    };

    let mut builder = FactsPipelineBuilder::new()
        .with_registry(registry)
        .with_config(config);

    if let Some(c) = cache {
        builder = builder.with_cache(c);
    }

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
/// When `pre_resolved` is `Some`, the surviving resolution cache entries are
/// passed to the pipeline builder so the resolve loop can skip the reducer
/// chain for already-resolved specifiers.
///
/// Returns `(result, build_timing)` where `build_timing` contains per-phase
/// and per-reducer breakdowns from the full facts pipeline.
fn run_pipeline(
    input: &PipelineInput<'_>,
    registry: FactCollectorRegistry,
    cache: Option<Arc<dyn FactsCache>>,
    config: FilescopeConfig,
    reducer_cache: &mut ReducerCache,
    pre_resolved: Option<Vec<ResolutionCacheEntry>>,
) -> (GraphBuildResult, BuildTiming) {
    let mut builder = FactsPipelineBuilder::new()
        .with_registry(registry)
        .with_config(config);
    if let Some(ref c) = cache {
        if let Some(interner) = c.take_interner() {
            builder = builder.with_base_interner(interner);
        }
    }
    if let Some(c) = cache {
        builder = builder.with_cache(c);
    }
    if let Some(entries) = pre_resolved {
        builder = builder.with_pre_resolved(entries);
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

/// Loads the persistent resolution cache and applies per-scope invalidation.
///
/// Returns `None` (cold start) when:
/// - No cache backend is configured
/// - No resolution cache file exists on disk
/// - The invalidation key (file set + config hash) mismatches
///
/// When the key matches, entries are filtered by scope, changed-file set, and
/// the `topology_changed` flag:
/// - **Global** entries are discarded if any file changed.
/// - **Core / FileLocal** entries are discarded when a changed file lives in
///   the same directory as the entry's `from_dir` key prefix.
/// - **TopologyDependent** entries survive source-only changes and are only
///   discarded when `topology_changed` is `true`.
fn load_and_invalidate_resolution_cache(
    cache: &Option<Arc<dyn FactsCache>>,
    inv_key: &[u8; 8],
    changed: &FxHashSet<String>,
    topology_changed: bool,
) -> Option<Vec<ResolutionCacheEntry>> {
    let c = cache.as_ref()?;
    let res_cache = c.load_resolution_cache()?;
    if res_cache.invalidation_key != *inv_key {
        return None; // Key mismatch — start cold.
    }

    let has_changes = !changed.is_empty();

    // Pre-compute the set of directories that contain changed files so the
    // per-entry filter is O(1) instead of O(changed_files).
    let changed_dirs: FxHashSet<&str> = changed
        .iter()
        .map(|cf| cf.rfind('/').map_or("", |i| &cf[..i]))
        .collect();

    let surviving: Vec<ResolutionCacheEntry> = res_cache
        .entries
        .into_iter()
        .filter(|entry| {
            let from_dir = entry.key.split('\0').next().unwrap_or("");
            match entry.resolution.scope {
                CachedCacheScope::Core | CachedCacheScope::FileLocal => {
                    // Invalidate entries whose from_dir matches a changed file's directory.
                    !changed_dirs.contains(from_dir)
                }
                CachedCacheScope::TopologyDependent => {
                    // Keep when topology is unchanged — source-only changes do not affect
                    // workspace package, tsconfig paths, or lockfile resolutions.
                    // Discard only when the topology invalidation key changed.
                    !topology_changed
                }
                CachedCacheScope::Global => {
                    // Discard all global entries if any file changed.
                    !has_changes
                }
            }
        })
        .collect();

    Some(surviving)
}

/// Computes the invalidation key for the resolution cache.
///
/// The key is an xxHash3-64 digest of the order-independent file set hash and
/// config hash. Using `order_independent_hash` avoids the O(n log n) sort and
/// Vec allocation of the previous approach while still detecting any change to
/// the set of files or config flags that would make cached resolutions stale.
fn resolution_invalidation_key(file_set: &FxHashSet<String>, config: &FilescopeConfig) -> [u8; 8] {
    let mut hasher_input = Vec::new();
    hasher_input.extend_from_slice(&order_independent_hash(file_set));
    hasher_input.extend_from_slice(&config.content_hash().to_le_bytes());
    xxh3_64(&hasher_input).to_le_bytes()
}

/// Computes the invalidation key for the graph cache.
///
/// The key is an xxHash3-64 digest of the HEAD revision (or a zero byte as
/// fallback), the order-independent file set hash, and the config hash. Using
/// `order_independent_hash` avoids the O(n log n) sort and Vec allocation of
/// the previous approach while still invalidating the cache on any change to
/// HEAD, the set of files, or config flags.
fn graph_invalidation_key(
    file_set: &FxHashSet<String>,
    config: &FilescopeConfig,
    head_rev: Option<&str>,
) -> [u8; 8] {
    let mut input = Vec::new();
    if let Some(rev) = head_rev {
        input.extend_from_slice(rev.as_bytes());
    }
    input.push(0);
    input.extend_from_slice(&order_independent_hash(file_set));
    input.extend_from_slice(&config.content_hash().to_le_bytes());
    xxh3_64(&input).to_le_bytes()
}

/// Computes the invalidation key for the workspace topology cache.
///
/// The key is an xxHash3-64 digest of:
/// 1. The order-independent file set hash (detects added/removed files, including package.json files).
/// 2. The content hashes of all package.json files in the set, sorted by path for determinism.
///
/// This means the key changes whenever a package.json is added, removed, or edited —
/// the three events that can change workspace topology.
fn topology_invalidation_key(
    file_set: &FxHashSet<String>,
    cache: Option<&Arc<dyn FactsCache>>,
) -> [u8; 8] {
    let mut hasher_input = Vec::new();
    // File set hash — detects added/removed files.
    hasher_input.extend_from_slice(&order_independent_hash(file_set));
    // Package.json content hashes — detects edits to existing manifests.
    if let Some(c) = cache {
        let mut pkg_hashes: Vec<([u8; 8], &str)> = Vec::new();
        for path in file_set.iter() {
            if path.ends_with("package.json") {
                if let Some(fact) = c.get_by_path(path) {
                    pkg_hashes.push((fact.content_hash, path.as_str()));
                }
            }
        }
        // Sort by path for determinism regardless of hash map iteration order.
        pkg_hashes.sort_by(|a, b| a.1.cmp(b.1));
        for (hash, _) in &pkg_hashes {
            hasher_input.extend_from_slice(hash);
        }
    }
    xxh3_64(&hasher_input).to_le_bytes()
}

/// Determines which root-relative paths have changed since the last cache write.
///
/// A file is "changed" if the [`CacheValidator`] says it is not unchanged
/// (OID or stat mismatch). When no validator is available, all files are
/// considered changed so the caller falls back to a cold start.
fn changed_file_set(
    all_files: &[PathBuf],
    root: &Path,
    cache_validator: Option<&CacheValidator>,
) -> FxHashSet<String> {
    let validator = match cache_validator {
        Some(v) => v,
        None => {
            return all_files
                .iter()
                .filter_map(|p| {
                    p.strip_prefix(root)
                        .ok()
                        .map(|r| r.to_string_lossy().into_owned())
                })
                .collect();
        }
    };
    all_files
        .iter()
        .filter_map(|abs_path| {
            if validator.is_unchanged(abs_path, root) {
                None
            } else {
                abs_path
                    .strip_prefix(root)
                    .ok()
                    .map(|r| r.to_string_lossy().into_owned())
            }
        })
        .collect()
}

/// Converts pipeline resolution entries to the persistent cache format.
///
/// Resolves [`FileId`] handles back to root-relative path strings via the
/// interner so the cache file is self-contained across runs where the
/// interner is rebuilt from scratch.
fn build_resolution_cache_entries(
    entries: &[(String, SpecifierResolution, String, CacheScope)],
    result: &GraphBuildResult,
) -> Vec<ResolutionCacheEntry> {
    entries
        .iter()
        .map(|(key, resolution, reducer_name, scope)| {
            let (resolved_path, is_external, external_package) = match resolution {
                SpecifierResolution::Resolved { file_id } => {
                    let path = file_id.resolve(&result.interner).to_owned();
                    (path, false, String::new())
                }
                SpecifierResolution::External { package_name } => {
                    (String::new(), true, package_name.clone())
                }
                SpecifierResolution::Unresolved | SpecifierResolution::Skip => {
                    (String::new(), false, String::new())
                }
            };
            ResolutionCacheEntry {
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
            }
        })
        .collect()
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
