//! `SymlinkTargetEdgeReducer` adds an edge from a symlink file to the file that it points to.

use soll_core::path::RootRelativePath;
use soll_core::FileId;

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

/// Adds an edge from an imported symlink to its real target inside the repository.
///
/// A loader that reads the symlink reads the target, so a change of the target
/// changes each file that imports the symlink. The edge to the symlink path stays.
/// A target outside the repository, a target that is not in the graph and a link
/// that does not exist add no edge. The reducer reads the file system on each build
/// and stores nothing.
#[derive(Debug, Default)]
pub struct SymlinkTargetEdgeReducer;

impl SymlinkTargetEdgeReducer {
    /// Creates a new `SymlinkTargetEdgeReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl GraphReducer for SymlinkTargetEdgeReducer {
    fn name(&self) -> &str {
        "SymlinkTargetEdges"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let imported: Vec<(FileId, RootRelativePath)> = ctx
            .graph
            .nodes_by_path()
            .filter(|node| ctx.graph.imported_by_count(node.file_id) > 0)
            .map(|node| (node.file_id, node.path.clone()))
            .collect();
        let mut real_root = None;
        let mut edges = Vec::new();
        for (from, path) in imported {
            let absolute = ctx.root.join(path.as_str());
            let is_link = std::fs::symlink_metadata(&absolute)
                .is_ok_and(|metadata| metadata.file_type().is_symlink());
            if !is_link {
                continue;
            }
            let Ok(real) = std::fs::canonicalize(&absolute) else {
                continue;
            };
            let root = real_root.get_or_insert_with(|| {
                std::fs::canonicalize(ctx.root).unwrap_or_else(|_| ctx.root.to_path_buf())
            });
            let Some(relative) = RootRelativePath::from_absolute(&real, root) else {
                continue;
            };
            let to = FileId::from_root_relative(&relative, ctx.interner);
            if to == from
                || ctx.graph.node(to).is_none()
                || ctx.graph.imports(from).any(|edge| edge.to == to)
            {
                continue;
            }
            edges.push(FileEdge {
                from,
                to,
                kind: EdgeKind::Resolved,
                is_type_only: false,
                symbol_flow: None,
                raw_specifier: None,
            });
        }
        for edge in edges {
            ctx.graph.add_edge(edge);
        }
    }
}
