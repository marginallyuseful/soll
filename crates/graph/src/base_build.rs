//! Base graph construction from extracted facts.
//!
//! [`BaseGraphBuilder`] is the first stage of the reducer pipeline. It consumes
//! a [`FactsMap`] and produces an [`ImportGraph`] containing one [`FileNode`]
//! per fact, with no edges.
//!
//! Why no edges here: edge creation (resolving import specifiers to target
//! `FileId`s) is deferred to specifier-reducer stages that run after this
//! builder. This separation keeps each pipeline stage single-responsibility and
//! makes the node-creation step safe to run without any resolver context.

use std::path::Path;

use filescope_core::annotations::Annotations;
use filescope_core::ids::FileId;
use filescope_core::Interner;
use filescope_facts::types::FactsMap;

use crate::types::{FileNode, ImportGraph};

/// Builds a base [`ImportGraph`] from extracted facts.
///
/// Creates one [`FileNode`] per [`FileFact`](filescope_facts::types::FileFact)
/// in the map. All edges are deferred to the specifier-reducer pipeline, so
/// the returned graph has `edge_count == 0`.
pub struct BaseGraphBuilder;

impl BaseGraphBuilder {
    /// Build a base graph from facts.
    ///
    /// Iterates the `FactsMap` and inserts one [`FileNode`] per
    /// [`FileFact`](filescope_facts::types::FileFact). Node paths are stored
    /// directly as [`RootRelativePath`](filescope_core::path::RootRelativePath)
    /// values — the same root-relative keys already present in each [`FileFact`].
    /// No root-join or stripping is required here.
    ///
    /// Node annotations default to empty; the `BarrelClassifierReducer`
    /// enrichment reducer writes barrel classification later.
    pub fn build(facts: &FactsMap, _root: &Path, interner: &mut Interner) -> ImportGraph {
        let mut graph = ImportGraph::new();

        for (_file_id, fact) in facts.iter() {
            FileId::debug_assert_relative(fact.file_id.0, interner);
            graph.add_node(FileNode {
                file_id: fact.file_id,
                path: fact.path.clone(),
                annotations: Annotations::new(),
            });
        }

        graph
    }
}
