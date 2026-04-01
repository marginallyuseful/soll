//! Convenience builder that wires the full facts → base graph → reducer pipeline.
//!
//! [`FactsPipelineBuilder`] is the drop-in replacement for the old
//! [`GraphBuilder`](crate::build::GraphBuilder). It produces the same
//! [`GraphBuildResult`](crate::build::GraphBuildResult) but via the new
//! architecture: fact extraction → base graph → reducer pipeline.

use std::path::{Path, PathBuf};

use filescope_core::{DiagnosticBag, Interner, Vfs, WorkspaceTopology};
use filescope_facts::collection::collect_facts;

use crate::base_build::BaseGraphBuilder;
use crate::build::GraphBuildResult;
use crate::reducer::builtins::content_hash::ContentHashReducer;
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
        let mut graph = BaseGraphBuilder::build(&facts, &mut self.interner);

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
