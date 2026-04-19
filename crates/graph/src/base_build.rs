//! Base graph construction from extracted facts.
//!
//! [`BaseGraphBuilder`] is the first stage of the reducer pipeline. It consumes
//! a [`FactsMap`] and produces an [`ImportGraph`] containing one [`FileNode`]
//! per source file (with import/export data from facts) plus one leaf node per
//! discovered file that has no parser support (e.g. YAML, Markdown, JSON).
//! Annotations from the parser (e.g. GHA job metadata) are propagated onto the
//! corresponding graph nodes so downstream consumers can read them directly.
//!
//! Why no edges here: edge creation (resolving import specifiers to target
//! `FileId`s) is deferred to specifier-reducer stages that run after this
//! builder. This separation keeps each pipeline stage single-responsibility and
//! makes the node-creation step safe to run without any resolver context.

use std::path::{Path, PathBuf};

use soll_core::annotations::Annotations;
use soll_core::ids::FileId;
use soll_core::path::RootRelativePath;
use soll_core::Interner;
use soll_facts::types::FactsMap;

use crate::types::{FileNode, ImportGraph};

/// Builds a base [`ImportGraph`] from extracted facts and all discovered files.
///
/// Creates one [`FileNode`] per [`FileFact`](soll_facts::types::FileFact)
/// in the map, plus one leaf [`FileNode`] for each discovered file that has
/// no corresponding fact (parser-unsupported files like YAML, Markdown, etc.).
/// All edges are deferred to the specifier-reducer pipeline, so the returned
/// graph has `edge_count == 0`.
pub struct BaseGraphBuilder;

impl BaseGraphBuilder {
    /// Build a base graph from facts and all discovered files.
    ///
    /// Files with facts get a node from their [`FileFact`], with annotations
    /// from the parser propagated onto the graph node. Files without facts
    /// (no parser support) get an isolated leaf node so they participate in the
    /// affected set when directly changed.
    pub fn build(
        facts: &FactsMap,
        all_files: &[PathBuf],
        root: &Path,
        interner: &mut Interner,
    ) -> ImportGraph {
        let mut graph = ImportGraph::new();

        // Phase 1: Add nodes for files with extracted facts.
        for (_file_id, fact) in facts.iter() {
            FileId::debug_assert_relative(fact.file_id.0, interner);
            graph.add_node(FileNode {
                file_id: fact.file_id,
                path: fact.path.clone(),
                annotations: fact.parsed.annotations.clone(),
            });
        }

        // Phase 2: Add leaf nodes for discovered files without facts.
        for file_path in all_files {
            if let Some(rel) = RootRelativePath::from_absolute(file_path, root) {
                let id = interner.intern(rel.as_str());
                let file_id = FileId::new(id);
                if graph.node(file_id).is_none() {
                    graph.add_node(FileNode {
                        file_id,
                        path: rel,
                        annotations: Annotations::new(),
                    });
                }
            }
        }

        graph
    }
}
