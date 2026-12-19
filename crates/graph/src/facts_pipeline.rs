//! Convenience builder that wires the full facts → base graph → reducer pipeline.
//!
//! [`FactsPipelineBuilder`] is the primary graph construction API. It replaces
//! the former `GraphBuilder` with a facts-based architecture: fact extraction →
//! base graph → reducer pipeline.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::time::Instant;

use rustc_hash::{FxHashMap, FxHashSet};

use soll_core::config::SollConfig;
use soll_core::{DiagnosticBag, FileId, Interner, Vfs, WorkspaceTopology};
use soll_facts::collection::{collect_facts, discover_preset_configs, CollectFactsContext};
pub use soll_facts::collection::{CollectFactsTiming, ParseTimingProfile};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_git_index::CacheValidator;
use soll_parser::types::ParsedFile;
use soll_resolver::extension_probing::ExtensionIndex;
use soll_store::traits::BlobCache;
use soll_store::types::ResolutionCacheEntry;
use soll_store::types::ResolvedManifest;

use crate::base_build::BaseGraphBuilder;
use crate::compose::{compose_pipeline, PluginReducers};
use crate::resolution_stamp::{resolution_stamp, StampInputs};
use crate::types::ImportGraph;

/// The output of graph construction: the fully constructed graph plus
/// all intermediate data needed for downstream analysis.
pub struct GraphBuildResult {
    /// The constructed import graph with forward and reverse indices.
    pub graph: ImportGraph,
    /// All parsed files keyed by their interned file id.
    pub parsed_files: HashMap<FileId, ParsedFile>,
    /// Any diagnostics produced during parsing or resolution.
    pub diagnostics: DiagnosticBag,
    /// The interner containing all interned strings from this build.
    pub interner: Interner,
    /// Per-file parse timing profile with p95 outliers.
    pub parse_timing: ParseTimingProfile,
    /// Per-file content hashes extracted from the facts map.
    ///
    /// Each entry is `(root_relative_path, content_hash)`. Used by the
    /// git-aware cache to write manifests after the pipeline completes.
    /// Empty when no cache integration is needed.
    pub content_hashes: Vec<(String, [u8; 8])>,
}
use crate::reducer::pipeline::{PipelineAttribution, PipelineTiming};
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// Per-phase wall-clock timing returned by [`FactsPipelineBuilder::build`].
///
/// Lets callers surface granular pipeline timing in the CLI output envelope
/// without embedding measurement logic in unrelated layers.
#[derive(Default)]
pub struct BuildTiming {
    /// Time spent in `collect_facts` (parsing all source files) in milliseconds.
    pub facts_ms: u64,
    /// Time spent in the parallel parse sub-phase within `collect_facts` in milliseconds.
    pub facts_parallel_ms: u64,
    /// Time spent in the sequential merge sub-phase within `collect_facts` in milliseconds.
    pub facts_merge_ms: u64,
    /// Time spent in `BaseGraphBuilder::build` (constructing base graph nodes) in milliseconds.
    pub base_graph_ms: u64,
    /// Microseconds spent in `collect_facts` plus preset discovery.
    pub facts_us: u64,
    /// Microseconds spent building the base graph.
    pub base_graph_us: u64,
    /// Microseconds spent materializing pre-resolved cache entries.
    pub pre_resolved_us: u64,
    /// Microseconds spent in `Pipeline::execute` (all reducers).
    pub reducers_us: u64,
    /// Microseconds spent assembling the result (parsed files, content hashes).
    pub assembly_us: u64,
    /// Per-reducer timing from the [`Pipeline::execute`] call.
    pub pipeline: PipelineTiming,
    /// Per-collector wall-clock timing from fact collection.
    ///
    /// Each entry is `(collector_name, total_ms_across_all_files)`. Populated
    /// only when collectors are registered; empty when the registry is empty.
    pub fact_collectors: Vec<(String, u64)>,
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
    /// Stamp of the resolution inputs of this run, stored next to the
    /// resolution cache entries.
    pub resolution_stamp: [u8; 8],
}

/// In-memory form of the persistent resolution cache: key to resolution and
/// the name of the reducer that produced it.
type PreResolvedMap = FxHashMap<String, (SpecifierResolution, String)>;

/// Convenience builder that wires up the full facts-based pipeline.
///
/// Produces the same result as the old `GraphBuilder` but via the new
/// architecture: `collect_facts` → `BaseGraphBuilder` → `Pipeline` with
/// all 4 built-in reducers.
///
/// By default the builder registers all built-in fact collectors via
/// [`FactCollectorRegistry::with_defaults`]. Use [`with_registry`](Self::with_registry)
/// to override with a custom or empty registry.
pub struct FactsPipelineBuilder {
    /// String interner for paths, specifiers, and symbols.
    interner: Interner,
    /// Accumulated diagnostics from extraction and resolution.
    diagnostics: DiagnosticBag,
    /// Fact collectors to run on each source file after the core parse.
    ///
    /// Defaults to [`FactCollectorRegistry::with_defaults`] so all built-in
    /// collectors run. Callers can override via [`with_registry`](Self::with_registry).
    registry: FactCollectorRegistry,
    /// Pipeline configuration that controls which reducers are active.
    ///
    /// Defaults to [`SollConfig::default()`] which enables all reducers.
    /// Override via [`with_config`](Self::with_config).
    config: SollConfig,
    /// Optional pre-resolved entries loaded from a persistent resolution cache.
    ///
    /// Stored as serialization-stable [`ResolutionCacheEntry`] values because the
    /// interner is not available at load time. Conversion to the in-memory
    /// `FxHashMap<String, (SpecifierResolution, String)>` happens inside
    /// [`build`](Self::build) / [`build_with_attribution`](Self::build_with_attribution)
    /// where the interner can re-intern resolved paths.
    pre_resolved: Option<Vec<ResolutionCacheEntry>>,
    /// Stamp the `pre_resolved` entries were stored under.
    ///
    /// The entries are used only when it equals the stamp computed from the
    /// current resolution inputs.
    pre_resolved_stamp: Option<[u8; 8]>,
    /// Pre-populated interner loaded from a manifest's string table.
    ///
    /// When set, the parallel extraction phase in [`collect_facts`] seeds its
    /// [`ConcurrentInterner`](soll_core::ConcurrentInterner) from this
    /// interner, so cache-hit strings are found via the DashMap fast path
    /// (read-only shard lock) instead of the slow insert path. This
    /// eliminates ~520ms of per-string interning overhead on warm starts.
    base_interner: Option<Interner>,
    /// Plugin-contributed reducers to include in the pipeline.
    ///
    /// When `None`, [`compose_pipeline`] uses [`PluginReducers::empty()`] (no
    /// plugin reducers). Callers that have a `PluginRegistry` should call
    /// `registry.build_reducers()` and pass the result via
    /// [`with_plugin_reducers`](Self::with_plugin_reducers).
    plugin_reducers: Option<PluginReducers>,
}

/// Inputs to a single [`FactsPipelineBuilder::build`] invocation.
///
/// Groups the per-run parameters that the caller supplies at build time
/// (as opposed to builder-level configuration like cache or registry).
pub struct PipelineInput<'a> {
    /// Absolute paths of all source files to analyze.
    pub files: &'a [PathBuf],
    /// Workspace root — used for root-relative path computation.
    pub root: &'a Path,
    /// Resolved workspace topology (package boundaries, aliases).
    pub topology: &'a WorkspaceTopology,
    /// Virtual filesystem for reading source file contents.
    pub vfs: &'a dyn Vfs,
    /// Pre-built set of root-relative paths for O(1) extension-probe lookups.
    /// Pass `None` when not available (e.g. unit tests).
    pub file_set: Option<&'a FxHashSet<String>>,
    /// Pre-built extension index for single-lookup resolution.
    /// Pass `None` to fall back to `file_set` or VFS probing.
    pub extension_index: Option<&'a ExtensionIndex>,
    /// Git index-based cache validator for tier-1 cache eligibility.
    ///
    /// When present, files whose index OID and filesystem stat match are
    /// eligible for path-only cache lookups (no VFS read, no hashing).
    /// Pass `None` when no cache or no git info is available.
    pub cache_validator: Option<&'a CacheValidator>,
    /// Git index file sizes, keyed by root-relative path. Used to skip
    /// oversized files without stat syscalls.
    ///
    /// When present, the parallel extraction phase checks each file's size
    /// against this map before falling through to `vfs.file_size()`. Files
    /// not present in the map fall back to the normal stat path.
    /// Pass `None` when no git index is available.
    pub index_sizes: Option<&'a rustc_hash::FxHashMap<String, u32>>,
    /// Git-aware blob cache for content-addressed lookups.
    ///
    /// When present, the facts collection phase can use content-addressed
    /// tier-2 cache lookups to avoid redundant parsing across branches.
    /// Pass `None` when no blob cache is available.
    pub blob_cache: Option<&'a dyn BlobCache>,
    /// Resolved manifest with entries and changed_since for tier decisions.
    ///
    /// When present, the facts collection phase uses the manifest to determine
    /// which cache tier is appropriate for each file. Pass `None` when no
    /// manifest is available (disables manifest-driven tier selection).
    pub resolved_manifest: Option<&'a ResolvedManifest>,
    /// Compile-time source hash of the soll binary.
    ///
    /// Threaded through to the facts cache so that parser changes invalidate
    /// cached parse results even when file content is unchanged.
    pub source_hash: Option<&'a str>,
}

impl FactsPipelineBuilder {
    /// Create a new builder with empty interner, diagnostics, registry, and default config.
    pub fn new() -> Self {
        Self {
            interner: Interner::new(),
            diagnostics: DiagnosticBag::new(),
            registry: FactCollectorRegistry::new().with_defaults(),
            config: SollConfig::default(),
            pre_resolved: None,
            pre_resolved_stamp: None,
            base_interner: None,
            plugin_reducers: None,
        }
    }

    /// Sets the pipeline configuration to control which reducers are active.
    ///
    /// Replaces the default config. The config drives [`compose_pipeline`] which
    /// conditionally includes reducers based on feature flags.
    pub fn with_config(mut self, config: SollConfig) -> Self {
        self.config = config;
        self
    }

    /// Seeds the resolve loop with pre-resolved entries from a persistent cache.
    ///
    /// Accepts serialization-stable [`ResolutionCacheEntry`] values that were
    /// loaded from disk and filtered for invalidation by the caller. The builder
    /// converts these to the in-memory `FxHashMap<String, (SpecifierResolution, String)>`
    /// inside [`build`](Self::build) where the interner is available to re-intern
    /// resolved paths into fresh [`FileId`] handles.
    pub fn with_pre_resolved(mut self, entries: Vec<ResolutionCacheEntry>) -> Self {
        self.pre_resolved = Some(entries);
        self
    }

    /// Sets the resolution stamp the pre-resolved entries were stored under.
    ///
    /// Entries without a matching stamp are discarded, so a change of any
    /// resolution input cannot be served from the persistent cache.
    pub fn with_pre_resolved_stamp(mut self, stamp: Option<[u8; 8]>) -> Self {
        self.pre_resolved_stamp = stamp;
        self
    }

    /// Sets the fact collector registry to use during extraction.
    ///
    /// Replaces the default empty registry with the provided one. Call this
    /// before [`build`](Self::build) to enable collector-based extraction
    /// (e.g. test case detection, jest.mock() edge discovery).
    pub fn with_registry(mut self, registry: FactCollectorRegistry) -> Self {
        self.registry = registry;
        self
    }

    /// Seeds the pipeline with a pre-populated interner from a manifest.
    ///
    /// When a manifest's `interner_strings` is available, the interner contains
    /// all strings from the previous build. The parallel extraction phase starts
    /// with this interner via [`ConcurrentInterner::from_interner`] instead of
    /// an empty one, so cache-hit strings are found via the fast path.
    pub fn with_base_interner(mut self, interner: Interner) -> Self {
        self.base_interner = Some(interner);
        self
    }

    /// Sets the plugin-contributed reducers to include in the pipeline.
    ///
    /// When a `PluginRegistry` is available, call `registry.build_reducers()`
    /// and pass the result here. When not set, the pipeline runs with only
    /// core reducers (no plugin specifier/graph/enrichment reducers).
    pub fn with_plugin_reducers(mut self, reducers: PluginReducers) -> Self {
        self.plugin_reducers = Some(reducers);
        self
    }

    /// Converts pre-resolved cache entries into the in-memory map the pipeline
    /// uses for cache lookups during specifier resolution.
    ///
    /// Re-interns resolved paths against the current interner so that
    /// `SpecifierResolution::Resolved { file_id }` values carry valid
    /// [`FileId`] handles for this build session.
    fn materialize_pre_resolved(
        entries: &[ResolutionCacheEntry],
        interner: &mut soll_core::Interner,
    ) -> FxHashMap<String, (SpecifierResolution, String)> {
        entries
            .iter()
            .map(|entry| {
                let resolution = if entry.resolution.is_external {
                    SpecifierResolution::External {
                        package_name: entry.resolution.external_package.clone(),
                    }
                } else if entry.resolution.resolved_path.is_empty() {
                    SpecifierResolution::Unresolved
                } else {
                    let id = interner.intern(&entry.resolution.resolved_path);
                    SpecifierResolution::Resolved {
                        file_id: FileId::new(id),
                    }
                };
                (
                    entry.key.clone(),
                    (resolution, entry.resolution.reducer_name.clone()),
                )
            })
            .collect()
    }

    /// Computes the resolution stamp and materializes the persistent entries
    /// when they were stored under the same stamp.
    fn stamped_pre_resolved(
        &mut self,
        input: &PipelineInput<'_>,
        facts: &soll_facts::types::FactsMap,
        pipeline: &crate::reducer::pipeline::Pipeline,
    ) -> (Option<PreResolvedMap>, [u8; 8]) {
        let reducer_names: Vec<&str> = pipeline.specifier_reducer_names().collect();
        let stamp = resolution_stamp(&StampInputs {
            root: input.root,
            files: input.files,
            file_set: input.file_set,
            topology: input.topology,
            facts,
            vfs: input.vfs,
            reducer_names: &reducer_names,
            source_hash: input.source_hash,
        });
        let map = if self.pre_resolved_stamp == Some(stamp) {
            self.pre_resolved
                .as_deref()
                .map(|entries| Self::materialize_pre_resolved(entries, &mut self.interner))
        } else {
            None
        };
        (map, stamp)
    }

    /// Build the import graph from a set of source files.
    ///
    /// Runs the full pipeline: fact extraction → base graph → specifier
    /// resolution (extension probing + workspace) → barrel classification
    /// → content hash enrichment.
    ///
    /// Returns the graph result together with a [`BuildTiming`] breakdown
    /// so callers can surface per-phase durations in output envelopes.
    pub fn build(
        mut self,
        input: &PipelineInput<'_>,
        reducer_cache: &mut crate::reducer::cache::ReducerCache,
    ) -> (GraphBuildResult, BuildTiming) {
        // Phase 1: Extract facts from all files — measure wall-clock time.
        let facts_start = Instant::now();
        let collect_ctx = CollectFactsContext {
            root: input.root,
            vfs: input.vfs,
            registry: &self.registry,
            cache_validator: input.cache_validator,
            index_sizes: input.index_sizes,
            blob_cache: input.blob_cache,
            resolved_manifest: input.resolved_manifest,
            source_hash: input.source_hash,
        };
        let (mut facts, parse_timing, collect_timing) = collect_facts(
            input.files,
            &mut self.interner,
            &mut self.diagnostics,
            &collect_ctx,
            self.base_interner.take(),
        );

        // Phase 1b: Discover and extract preset config files referenced by jest_config
        // annotations. Preset files that were absent from `input.files` are added to
        // the facts map here so the reducer can build edges for them in Phase 3.
        discover_preset_configs(
            &mut facts,
            &mut self.interner,
            input.vfs,
            input.root,
            &self.registry,
            &mut self.diagnostics,
        );

        let facts_ms = facts_start.elapsed().as_millis() as u64;
        let facts_us = facts_start.elapsed().as_micros() as u64;

        // Phase 2: Build base graph (nodes only, no edges) — measure wall-clock time.
        let base_graph_start = Instant::now();
        let mut graph =
            BaseGraphBuilder::build(&facts, input.files, input.root, &mut self.interner);
        let base_graph_ms = base_graph_start.elapsed().as_millis() as u64;
        let base_graph_us = base_graph_start.elapsed().as_micros() as u64;
        let pre_resolved_start = Instant::now();

        // Phase 3: Run the reducer pipeline — returns per-reducer timing.
        // Convert pre-resolved cache entries to in-memory map before entering
        // the resolve loop. This must happen after interner is populated by
        // fact collection so that new strings don't collide.
        let plugin_reducers = self
            .plugin_reducers
            .take()
            .unwrap_or_else(PluginReducers::empty);
        let pipeline = compose_pipeline(&self.config, plugin_reducers);
        let (pre_resolved_map, resolution_stamp) =
            self.stamped_pre_resolved(input, &facts, &pipeline);
        let pre_resolved_us = pre_resolved_start.elapsed().as_micros() as u64;

        let reducers_start = Instant::now();
        let pipeline_timing = {
            let mut ctx = ReducerContext {
                graph: &mut graph,
                facts: &facts,
                interner: &mut self.interner,
                vfs: input.vfs,
                root: input.root,
                diagnostics: &mut self.diagnostics,
                topology: input.topology,
                file_set: input.file_set,
                extension_index: input.extension_index,
                config: Some(&self.config),
                reducer_cache,
            };
            pipeline.execute(&mut ctx, pre_resolved_map.as_ref())
        };
        let reducers_us = reducers_start.elapsed().as_micros() as u64;

        let assembly_start = Instant::now();
        // Collect parsed files and content hashes from facts before consuming.
        let parsed_files = facts
            .iter()
            .map(|(fid, fact)| (*fid, fact.parsed.clone()))
            .collect();

        let content_hashes: Vec<(String, [u8; 8])> = facts
            .iter()
            .map(|(_fid, fact)| (fact.path.as_str().to_owned(), fact.content_hash.0))
            .collect();

        let result = GraphBuildResult {
            graph,
            parsed_files,
            diagnostics: self.diagnostics,
            interner: self.interner,
            parse_timing,
            content_hashes,
        };

        // Build per-collector timing entries. Currently we record 0 ms per
        // collector because individual collector durations are not yet
        // measured at the extract_file_fact level. The names are included
        // so consumers can enumerate which collectors were active.
        let fact_collectors: Vec<(String, u64)> = self
            .registry
            .collectors()
            .iter()
            .map(|c| (c.name().to_owned(), 0u64))
            .collect();
        let assembly_us = assembly_start.elapsed().as_micros() as u64;

        let timing = BuildTiming {
            facts_us,
            base_graph_us,
            pre_resolved_us,
            reducers_us,
            assembly_us,
            facts_ms,
            facts_parallel_ms: collect_timing.parse_parallel_ms,
            facts_merge_ms: collect_timing.merge_sequential_ms,
            base_graph_ms,
            pipeline: pipeline_timing,
            fact_collectors,
            cache_tier1_hits: collect_timing.cache_tier1_hits,
            cache_tier2_hits: collect_timing.cache_tier2_hits,
            cache_misses: collect_timing.cache_misses,
            cache_read_us: collect_timing.cache_read_us,
            cache_write_us: collect_timing.cache_write_us,
            resolution_stamp,
        };

        (result, timing)
    }

    /// Like [`build`](Self::build) but also returns [`PipelineAttribution`]
    /// recording which reducer resolved each specifier.
    ///
    /// Used by the `diagnose` command to determine which provisions
    /// are needed by observing what each reducer actually contributed.
    pub fn build_with_attribution(
        mut self,
        input: &PipelineInput<'_>,
        reducer_cache: &mut crate::reducer::cache::ReducerCache,
    ) -> (GraphBuildResult, BuildTiming, PipelineAttribution) {
        let facts_start = Instant::now();
        let collect_ctx = CollectFactsContext {
            root: input.root,
            vfs: input.vfs,
            registry: &self.registry,
            cache_validator: input.cache_validator,
            index_sizes: input.index_sizes,
            blob_cache: input.blob_cache,
            resolved_manifest: input.resolved_manifest,
            source_hash: input.source_hash,
        };
        let (mut facts, parse_timing, collect_timing) = collect_facts(
            input.files,
            &mut self.interner,
            &mut self.diagnostics,
            &collect_ctx,
            self.base_interner.take(),
        );

        // Phase 1b: Discover and extract preset config files referenced by jest_config
        // annotations (same as in `build`).
        discover_preset_configs(
            &mut facts,
            &mut self.interner,
            input.vfs,
            input.root,
            &self.registry,
            &mut self.diagnostics,
        );

        let facts_ms = facts_start.elapsed().as_millis() as u64;

        let base_graph_start = Instant::now();
        let mut graph =
            BaseGraphBuilder::build(&facts, input.files, input.root, &mut self.interner);
        let base_graph_ms = base_graph_start.elapsed().as_millis() as u64;

        let plugin_reducers = self
            .plugin_reducers
            .take()
            .unwrap_or_else(PluginReducers::empty);
        let pipeline = compose_pipeline(&self.config, plugin_reducers);
        let (pre_resolved_map, resolution_stamp) =
            self.stamped_pre_resolved(input, &facts, &pipeline);

        let (pipeline_timing, attribution) = {
            let mut ctx = ReducerContext {
                graph: &mut graph,
                facts: &facts,
                interner: &mut self.interner,
                vfs: input.vfs,
                root: input.root,
                diagnostics: &mut self.diagnostics,
                topology: input.topology,
                file_set: input.file_set,
                extension_index: input.extension_index,
                config: Some(&self.config),
                reducer_cache,
            };
            pipeline.execute_with_attribution(&mut ctx, pre_resolved_map.as_ref())
        };

        let parsed_files = facts
            .iter()
            .map(|(fid, fact)| (*fid, fact.parsed.clone()))
            .collect();

        let content_hashes: Vec<(String, [u8; 8])> = facts
            .iter()
            .map(|(_fid, fact)| (fact.path.as_str().to_owned(), fact.content_hash.0))
            .collect();

        let result = GraphBuildResult {
            graph,
            parsed_files,
            diagnostics: self.diagnostics,
            interner: self.interner,
            parse_timing,
            content_hashes,
        };

        let fact_collectors: Vec<(String, u64)> = self
            .registry
            .collectors()
            .iter()
            .map(|c| (c.name().to_owned(), 0u64))
            .collect();

        let timing = BuildTiming {
            facts_ms,
            facts_parallel_ms: collect_timing.parse_parallel_ms,
            facts_merge_ms: collect_timing.merge_sequential_ms,
            base_graph_ms,
            pipeline: pipeline_timing,
            fact_collectors,
            cache_tier1_hits: collect_timing.cache_tier1_hits,
            cache_tier2_hits: collect_timing.cache_tier2_hits,
            cache_misses: collect_timing.cache_misses,
            cache_read_us: collect_timing.cache_read_us,
            cache_write_us: collect_timing.cache_write_us,
            resolution_stamp,
            ..BuildTiming::default()
        };

        (result, timing, attribution)
    }
}

impl Default for FactsPipelineBuilder {
    fn default() -> Self {
        Self::new()
    }
}
