//! Convenience builder that wires the full facts → base graph → reducer pipeline.
//!
//! [`FactsPipelineBuilder`] is the primary graph construction API. It replaces
//! the former `GraphBuilder` with a facts-based architecture: fact extraction →
//! base graph → reducer pipeline.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::time::Instant;

use rustc_hash::FxHashSet;

use filescope_core::{DiagnosticBag, FileId, Interner, Vfs, WorkspaceTopology};
use filescope_facts::collection::collect_facts;
pub use filescope_facts::collection::{CollectFactsTiming, ParseTimingProfile};
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_parser::types::ParsedFile;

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
}

impl FactsPipelineBuilder {
    /// Create a new builder with empty interner, diagnostics, and registry.
    pub fn new() -> Self {
        Self {
            interner: Interner::new(),
            diagnostics: DiagnosticBag::new(),
            registry: FactCollectorRegistry::new(),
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
        };

        (result, timing)
    }
}

impl Default for FactsPipelineBuilder {
    fn default() -> Self {
        Self::new()
    }
}
