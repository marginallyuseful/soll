//! BFS traversal for computing the transitive closure in both directions.
//!
//! Given a root file, performs two BFS passes:
//! 1. **Forward** -- follows `imports(file_id)` to find transitive dependencies.
//! 2. **Reverse** -- follows `imported_by(file_id)` to find transitive dependents.
//!
//! Results are merged into a single subgraph. Structural filters prune edges
//! during traversal so that filtered-out subtrees are excluded entirely.

use std::collections::{HashSet, VecDeque};
use std::path::Path;

use soll_core::path::normalize_path;
use soll_core::FileId;
use soll_graph::facts_pipeline::GraphBuildResult;
use soll_graph::types::{EdgeKind, FileEdge};

use crate::filter::predicate_matches_edge;
use crate::output::StructuralFilter;

/// A single collected edge:
/// `(from_file_id, from_path, to_path, kind_str, is_type_only, symbols, raw_specifier)`.
///
/// Used internally by the traversal to accumulate edge metadata before the
/// caller converts it into `InspectEdge` values. The `FileId` field lets
/// downstream code attach annotations without a second graph lookup.
/// `raw_specifier` is `None` for synthetic edges (no source-text specifier).
pub type CollectedEdge = (
    FileId,
    String,
    String,
    String,
    bool,
    Vec<String>,
    Option<String>,
);

/// An intermediate subgraph result from BFS traversal.
///
/// Contains raw data that the caller converts into `InspectData` by applying
/// display filters and resolving annotations. Node tuples are
/// `(path, file_id)` for downstream annotation lookup. Edge tuples carry
/// `(from_file_id, from_path, to_path, kind_str, is_type_only, symbols, raw_specifier)`.
pub struct TraversalResult {
    /// Nodes as `(git-root-relative path, FileId)`.
    pub nodes: Vec<(String, FileId)>,
    /// Edges with full metadata for downstream conversion.
    pub edges: Vec<CollectedEdge>,
}

/// Computes the transitive closure from `file_path` in both directions.
///
/// Returns `None` if `file_path` is not found in the graph. Otherwise returns
/// all nodes and edges reachable via forward (imports) and reverse (imported_by)
/// BFS, with structural filtering applied during traversal.
pub fn traverse(
    file_path: &str,
    root: &Path,
    result: &GraphBuildResult,
    structural_filter: &StructuralFilter,
) -> Option<TraversalResult> {
    let abs_path = normalize_path(&root.join(file_path));

    // Find the root node.
    let root_node = result.graph.nodes().find(|n| {
        n.path.as_str() == file_path || normalize_path(&n.path.to_path(root)) == abs_path
    })?;

    let root_id = root_node.file_id;
    let mut visited: HashSet<FileId> = HashSet::new();
    let mut collected_edges: Vec<CollectedEdge> = Vec::new();

    visited.insert(root_id);

    // Forward BFS: follow imports to find dependencies.
    bfs_direction(
        root_id,
        result,
        root,
        structural_filter,
        &mut visited,
        &mut collected_edges,
        Direction::Forward,
    );

    // Reverse BFS: follow imported_by to find dependents.
    bfs_direction(
        root_id,
        result,
        root,
        structural_filter,
        &mut visited,
        &mut collected_edges,
        Direction::Reverse,
    );

    // Build node list from visited set.
    let nodes: Vec<(String, FileId)> = visited
        .iter()
        .filter_map(|&fid| {
            let node = result.graph.node(fid)?;
            Some((node.path.as_str().to_owned(), fid))
        })
        .collect();

    Some(TraversalResult {
        nodes,
        edges: collected_edges,
    })
}

/// BFS direction selector.
enum Direction {
    Forward,
    Reverse,
}

/// Runs BFS in one direction, collecting newly discovered nodes and edges.
fn bfs_direction(
    start: FileId,
    result: &GraphBuildResult,
    root: &Path,
    structural_filter: &StructuralFilter,
    visited: &mut HashSet<FileId>,
    collected_edges: &mut Vec<CollectedEdge>,
    direction: Direction,
) {
    let mut queue: VecDeque<FileId> = VecDeque::new();
    queue.push_back(start);

    while let Some(current) = queue.pop_front() {
        let edges: Vec<&FileEdge> = match direction {
            Direction::Forward => result.graph.imports(current).collect(),
            Direction::Reverse => result.graph.imported_by(current).collect(),
        };

        for edge in edges {
            if !should_follow_edge(edge, structural_filter) {
                continue;
            }

            let (from_id, to_id) = (edge.from, edge.to);

            let neighbor = match direction {
                Direction::Forward => edge.to,
                Direction::Reverse => edge.from,
            };

            // Collect edge metadata.
            let from_path = resolve_path(from_id, result, root);
            let to_path = resolve_path(to_id, result, root);
            let kind_str = edge_kind_str(edge.kind, edge.is_type_only).to_string();
            let symbols = edge
                .symbol_flow
                .as_ref()
                .map(|f| {
                    f.names
                        .iter()
                        .map(|sym| sym.resolve(&result.interner).to_string())
                        .collect()
                })
                .unwrap_or_default();
            let raw_specifier = edge
                .raw_specifier
                .map(|ms| ms.resolve(&result.interner).to_string());

            collected_edges.push((
                from_id,
                from_path,
                to_path,
                kind_str,
                edge.is_type_only,
                symbols,
                raw_specifier,
            ));

            // Enqueue neighbor if not yet visited.
            if visited.insert(neighbor) {
                queue.push_back(neighbor);
            }
        }
    }
}

/// Tests whether an edge should be followed given the structural filter.
fn should_follow_edge(edge: &FileEdge, filter: &StructuralFilter) -> bool {
    match filter {
        StructuralFilter::All => true,
        StructuralFilter::Exclude(predicates) => {
            // Skip if ANY predicate matches.
            !predicates
                .iter()
                .any(|p| predicate_matches_edge(p, edge.kind, edge.is_type_only))
        }
        StructuralFilter::Include(predicates) => {
            // Follow only if ALL predicates match.
            predicates
                .iter()
                .all(|p| predicate_matches_edge(p, edge.kind, edge.is_type_only))
        }
    }
}

/// Converts an [`EdgeKind`] and `is_type_only` flag to a canonical display string.
fn edge_kind_str(kind: EdgeKind, is_type_only: bool) -> &'static str {
    if is_type_only {
        return "TypeOnly";
    }
    match kind {
        EdgeKind::Resolved => "Resolved",
        EdgeKind::Unresolved => "Unresolved",
        EdgeKind::TypeOnly => "TypeOnly",
        EdgeKind::InlineTypeOnly => "InlineTypeOnly",
        EdgeKind::Dynamic => "Dynamic",
        EdgeKind::SideEffect => "SideEffect",
    }
}

/// Resolves a [`FileId`] to a git-root-relative path string.
fn resolve_path(file_id: FileId, result: &GraphBuildResult, root: &Path) -> String {
    if let Some(node) = result.graph.node(file_id) {
        return node.path.as_str().to_owned();
    }
    let raw = file_id.resolve(&result.interner).to_string();
    let abs = std::path::PathBuf::from(&raw);
    abs.strip_prefix(root)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or(raw)
}
