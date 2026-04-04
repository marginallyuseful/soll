//! Convenience builder that wires the full facts → base graph → reducer pipeline.
//!
//! [`FactsPipelineBuilder`] is the primary graph construction API. It replaces
//! the former `GraphBuilder` with a facts-based architecture: fact extraction →
//! base graph → reducer pipeline.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use rustc_hash::{FxHashMap, FxHashSet};

use filescope_core::{DiagnosticBag, FileId, Interner, Vfs, WorkspaceTopology};
use filescope_facts::collection::collect_facts;
pub use filescope_facts::collection::{CollectFactsTiming, ParseTimingProfile};
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_parser::types::ParsedFile;
use filescope_store::traits::FactsCache;

use crate::base_build::BaseGraphBuilder;
use crate::reducer::builtins::content_hash::ContentHashReducer;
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
}
use crate::reducer::builtins::barrel_classifier::BarrelClassifierReducer;
use crate::reducer::builtins::extension_probe::ExtensionProbeReducer;
use crate::reducer::builtins::test_classifier::TestClassifierReducer;
use crate::reducer::builtins::workspace::WorkspaceReducer;
use crate::reducer::pipeline::{Pipeline, PipelineTiming};
use crate::reducer::types::ReducerContext;

/// Per-phase wall-clock timing returned by [`FactsPipelineBuilder::build`].
///
/// Lets callers surface granular pipeline timing in the CLI output envelope
/// without embedding measurement logic in unrelated layers.
pub struct BuildTiming {
    /// Time spent in `collect_facts` (parsing all source files) in milliseconds.
    pub facts_ms: u64,
    /// Time spent in the parallel parse sub-phase within `collect_facts` in milliseconds.
    pub facts_parallel_ms: u64,
    /// Time spent in the sequential merge sub-phase within `collect_facts` in milliseconds.
    pub facts_merge_ms: u64,
    /// Time spent in `BaseGraphBuilder::build` (constructing base graph nodes) in milliseconds.
    pub base_graph_ms: u64,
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
}

/// Convenience builder that wires up the full facts-based pipeline.
///
/// Produces the same result as the old `GraphBuilder` but via the new
/// architecture: `collect_facts` → `BaseGraphBuilder` → `Pipeline` with
/// all 4 built-in reducers.
///
/// By default the builder uses an empty [`FactCollectorRegistry`] (no
/// collectors). Use [`with_registry`](Self::with_registry) to register
/// collectors before calling [`build`](Self::build).
pub struct FactsPipelineBuilder {
    /// String interner for paths, specifiers, and symbols.
    interner: Interner,
    /// Accumulated diagnostics from extraction and resolution.
    diagnostics: DiagnosticBag,
    /// Fact collectors to run on each source file after the core parse.
    ///
    /// Defaults to an empty registry (no collectors). Callers can register
    /// built-in or custom collectors via [`with_registry`](Self::with_registry).
    registry: FactCollectorRegistry,
    /// Optional facts cache for skipping redundant parsing across runs.
    ///
    /// When set, the pipeline delegates to `collect_facts` with cache and
    /// git-unchanged parameters to enable three-tier cache lookups.
    cache: Option<Arc<dyn FactsCache>>,
}

impl FactsPipelineBuilder {
    /// Create a new builder with empty interner, diagnostics, and registry.
    pub fn new() -> Self {
        Self {
            interner: Interner::new(),
            diagnostics: DiagnosticBag::new(),
            registry: FactCollectorRegistry::new(),
            cache: None,
        }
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

    /// Sets the facts cache to use for three-tier parse avoidance.
    ///
    /// When set, `collect_facts` will check the cache before parsing each file.
    /// Combine with `git_unchanged` in the [`build`](Self::build) call for
    /// tier-1 path-only lookups.
    pub fn with_cache(mut self, cache: Arc<dyn FactsCache>) -> Self {
        self.cache = Some(cache);
        self
    }

    /// Build the import graph from a set of source files.
    ///
    /// Runs the full pipeline: fact extraction → base graph → specifier
    /// resolution (extension probing + workspace) → test classification
    /// → content hash enrichment.
    ///
    /// When `file_set` is `Some`, the extension-probe reducer uses O(1) set
    /// membership tests instead of per-path VFS stat calls. Pass `None` when
    /// the set is not available (e.g., in unit tests).
    ///
    /// Returns the graph result together with a [`BuildTiming`] breakdown
    /// so callers can surface per-phase durations in output envelopes.
    pub fn build(
        mut self,
        files: &[PathBuf],
        root: &Path,
        topology: &WorkspaceTopology,
        vfs: &dyn Vfs,
        file_set: Option<&FxHashSet<String>>,
        git_unchanged: Option<&FxHashSet<PathBuf>>,
    ) -> (GraphBuildResult, BuildTiming) {
        self.build_with_index(
            files,
            root,
            topology,
            vfs,
            file_set,
            None,
            git_unchanged,
        )
    }

    /// Like [`build`](Self::build) but also accepts a pre-built extension
    /// index for single-lookup specifier resolution.
    ///
    /// The `extension_index` maps extensionless stems and directory paths to
    /// the resolved file path with extension. When provided, the
    /// extension-probe reducer uses a single [`FxHashMap`] lookup instead of
    /// probing 5–6 candidates against `file_set`.
    pub fn build_with_index(
        mut self,
        files: &[PathBuf],
        root: &Path,
        topology: &WorkspaceTopology,
        vfs: &dyn Vfs,
        file_set: Option<&FxHashSet<String>>,
        extension_index: Option<&FxHashMap<String, String>>,
        git_unchanged: Option<&FxHashSet<PathBuf>>,
    ) -> (GraphBuildResult, BuildTiming) {
        // Phase 1: Extract facts from all files — measure wall-clock time.
        let facts_start = Instant::now();
        let (facts, parse_timing, collect_timing) = collect_facts(
            files,
            root,
            &mut self.interner,
            vfs,
            &mut self.diagnostics,
            &self.registry,
            self.cache.as_ref(),
            git_unchanged,
        );
        let facts_ms = facts_start.elapsed().as_millis() as u64;

        // Phase 2: Build base graph (nodes only, no edges) — measure wall-clock time.
        let base_graph_start = Instant::now();
        let mut graph = BaseGraphBuilder::build(&facts, root, &mut self.interner);
        let base_graph_ms = base_graph_start.elapsed().as_millis() as u64;

        // Phase 3: Run the reducer pipeline — returns per-reducer timing.
        let pipeline = Pipeline::new()
            .add_specifier_reducer(ExtensionProbeReducer::new())
            .add_specifier_reducer(WorkspaceReducer::new())
            .add_enrichment_reducer(TestClassifierReducer::new())
            .add_enrichment_reducer(BarrelClassifierReducer::new())
            .add_enrichment_reducer(ContentHashReducer::new());

        let pipeline_timing = {
            let mut ctx = ReducerContext {
                graph: &mut graph,
                facts: &facts,
                interner: &mut self.interner,
                vfs,
                root,
                diagnostics: &mut self.diagnostics,
                topology,
                file_set,
                extension_index,
            };
            pipeline.execute(&mut ctx)
        };

        // Collect parsed files from facts for backward compatibility.
        let parsed_files = facts
            .iter()
            .map(|(fid, fact)| (*fid, fact.parsed.clone()))
            .collect();

        let result = GraphBuildResult {
            graph,
            parsed_files,
            diagnostics: self.diagnostics,
            interner: self.interner,
            parse_timing,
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
        };

        (result, timing)
    }
}

impl Default for FactsPipelineBuilder {
    fn default() -> Self {
        Self::new()
    }
}
