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

use std::path::PathBuf;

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
    /// [`FileFact`](filescope_facts::types::FileFact). The `is_test_file` flag
    /// is set to `false` for all nodes; an enrichment reducer is responsible
    /// for updating that flag based on file-naming conventions.
    ///
    /// The `interner` parameter is accepted for consistency with the reducer
    /// pipeline signature; this implementation does not intern anything because
    /// all `FileId`s have already been interned during fact extraction.
    pub fn build(facts: &FactsMap, _interner: &mut Interner) -> ImportGraph {
        let mut graph = ImportGraph::new();

        for (_file_id, fact) in facts.iter() {
            graph.add_node(FileNode {
                file_id: fact.file_id,
                path: PathBuf::from(fact.path.as_str()),
                is_test_file: false,
            });
        }

        graph
    }
}
