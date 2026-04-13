//! Base graph construction from extracted facts.
//!
//! [`BaseGraphBuilder`] is the first stage of the reducer pipeline. It consumes
//! a [`FactsMap`] and produces an [`ImportGraph`] containing one [`FileNode`]
//! per source file (with import/export data from facts) plus one leaf node per
//! discovered file that has no parser support (e.g. YAML, Markdown, JSON).
//!
//! Why no edges here: edge creation (resolving import specifiers to target
//! `FileId`s) is deferred to specifier-reducer stages that run after this
//! builder. This separation keeps each pipeline stage single-responsibility and
//! makes the node-creation step safe to run without any resolver context.

use std::collections::HashSet;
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
    /// Files with facts get a node from their [`FileFact`]. Files without facts
    /// (no parser support) get an isolated leaf node so they participate in the
    /// affected set when directly changed.
    pub fn build(
        facts: &FactsMap,
        all_files: &[PathBuf],
        root: &Path,
        interner: &mut Interner,
    ) -> ImportGraph {
        let mut graph = ImportGraph::new();

        // Track file IDs of facts that were expanded into virtual nodes.
        // Phase 2 must skip these so the parent workflow file does not get
        // a redundant leaf node alongside its virtual job nodes.
        let mut virtual_expanded: HashSet<FileId> = HashSet::new();

        // Phase 1: Add nodes for files with extracted facts (source files).
        // If a fact has virtual_nodes, expand them into individual FileNodes
        // (one per virtual node) instead of creating a file-level node.
        for (_file_id, fact) in facts.iter() {
            if fact.parsed.virtual_nodes.is_empty() {
                // Standard path: one FileNode per source file.
                FileId::debug_assert_relative(fact.file_id.0, interner);
                graph.add_node(FileNode {
                    file_id: fact.file_id,
                    path: fact.path.clone(),
                    annotations: Annotations::new(),
                });
            } else {
                // Virtual node expansion: one FileNode per virtual node.
                // The file itself does NOT get a node — only its virtual children do.
                // Record the parent file's FileId so Phase 2 skips it.
                virtual_expanded.insert(fact.file_id);
                for vnode in &fact.parsed.virtual_nodes {
                    let vnode_path = RootRelativePath::new(vnode.path.clone());
                    let vnode_id = FileId::new(interner.intern(vnode_path.as_str()));
                    graph.add_node(FileNode {
                        file_id: vnode_id,
                        path: vnode_path,
                        annotations: vnode.annotations.clone(),
                    });
                }
            }
        }

        // Phase 2: Add leaf nodes for discovered files without facts.
        // Files whose facts were expanded as virtual nodes are skipped so the
        // parent workflow file does not appear alongside its virtual job nodes.
        for file_path in all_files {
            if let Some(rel) = RootRelativePath::from_absolute(file_path, root) {
                let id = interner.intern(rel.as_str());
                let file_id = FileId::new(id);
                // Skip files with facts (already in graph) and files that were
                // expanded into virtual nodes (should not have a file-level node).
                if graph.node(file_id).is_none() && !virtual_expanded.contains(&file_id) {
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
