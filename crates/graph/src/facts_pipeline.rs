//! Convenience builder that wires the full facts → base graph → reducer pipeline.
//!
//! [`FactsPipelineBuilder`] is the primary graph construction API. It replaces
//! the former `GraphBuilder` with a facts-based architecture: fact extraction →
//! base graph → reducer pipeline.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use filescope_core::{DiagnosticBag, FileId, Interner, Vfs, WorkspaceTopology};
use filescope_facts::collection::collect_facts;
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
}
use crate::reducer::builtins::extension_probe::ExtensionProbeReducer;
use crate::reducer::builtins::test_classifier::TestClassifierReducer;
use crate::reducer::builtins::workspace::WorkspaceReducer;
use crate::reducer::pipeline::Pipeline;
use crate::reducer::types::ReducerContext;

/// Convenience builder that wires up the full facts-based pipeline.
///
/// Produces the same result as the old `GraphBuilder` but via the new
/// architecture: `collect_facts` → `BaseGraphBuilder` → `Pipeline` with
/// all 4 built-in reducers.
pub struct FactsPipelineBuilder {
    /// String interner for paths, specifiers, and symbols.
    interner: Interner,
    /// Accumulated diagnostics from extraction and resolution.
    diagnostics: DiagnosticBag,
}

impl FactsPipelineBuilder {
    /// Create a new builder with empty interner and diagnostics.
    pub fn new() -> Self {
        Self {
            interner: Interner::new(),
            diagnostics: DiagnosticBag::new(),
        }
    }

    /// Build the import graph from a set of source files.
    ///
    /// Runs the full pipeline: fact extraction → base graph → specifier
    /// resolution (extension probing + workspace) → test classification
    /// → content hash enrichment.
    pub fn build(
        mut self,
        files: &[PathBuf],
        root: &Path,
        topology: &WorkspaceTopology,
        vfs: &dyn Vfs,
    ) -> GraphBuildResult {
        // Phase 1: Extract facts from all files.
        let facts = collect_facts(files, root, &mut self.interner, vfs, &mut self.diagnostics);

        // Phase 2: Build base graph (nodes only, no edges).
        let mut graph = BaseGraphBuilder::build(&facts, root, &mut self.interner);

        // Phase 3: Run the reducer pipeline.
        let pipeline = Pipeline::new()
            .add_specifier_reducer(ExtensionProbeReducer::new())
            .add_specifier_reducer(WorkspaceReducer::new())
            .add_enrichment_reducer(TestClassifierReducer::new())
            .add_enrichment_reducer(ContentHashReducer::new());

        {
            let mut ctx = ReducerContext {
                graph: &mut graph,
                facts: &facts,
                interner: &mut self.interner,
                vfs,
                root,
                diagnostics: &mut self.diagnostics,
                topology,
            };
            pipeline.execute(&mut ctx);
        }

        // Collect parsed files from facts for backward compatibility.
        let parsed_files = facts
            .iter()
            .map(|(fid, fact)| (*fid, fact.parsed.clone()))
            .collect();

        GraphBuildResult {
            graph,
            parsed_files,
            diagnostics: self.diagnostics,
            interner: self.interner,
        }
    }
}

impl Default for FactsPipelineBuilder {
    fn default() -> Self {
        Self::new()
    }
}
