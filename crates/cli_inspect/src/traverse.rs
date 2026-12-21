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
    /// Git-root-relative paths of the files that the root reaches through
    /// forward edges, without the root and without duplicates.
    pub imports: Vec<String>,
    /// Git-root-relative paths of the files that reach the root through
    /// reverse edges, without the root and without duplicates.
    pub importers: Vec<String>,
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
    traverse_with_depth(file_path, root, result, structural_filter, None)
}

/// Computes the closure from `file_path`, limited to `max_depth` edges in each direction.
///
/// `None` follows every edge, as [`traverse`] does. `Some(n)` expands a file
/// only when its distance from the root is below `n`, so `Some(1)` returns the
/// direct imports and importers and `Some(0)` returns only the root.
pub fn traverse_with_depth(
    file_path: &str,
    root: &Path,
    result: &GraphBuildResult,
    structural_filter: &StructuralFilter,
    max_depth: Option<usize>,
) -> Option<TraversalResult> {
    let abs_path = normalize_path(&root.join(file_path));

    // Find the root node.
    #[allow(clippy::disallowed_methods)]
    let root_node = result.graph.nodes().find(|n| {
        n.path.as_str() == file_path || normalize_path(&n.path.to_path(root)) == abs_path
    })?;

    let root_id = root_node.file_id;
    let mut collected_edges: Vec<CollectedEdge> = Vec::new();

    let mut walk = Walk {
        result,
        root,
        structural_filter,
        max_depth,
        collected_edges: &mut collected_edges,
        seen_edges: HashSet::new(),
    };
    let imports = bfs_direction(root_id, &mut walk, Direction::Forward);
    let importers = bfs_direction(root_id, &mut walk, Direction::Reverse);

    let mut visited: HashSet<FileId> = HashSet::new();
    visited.insert(root_id);
    visited.extend(imports.iter().chain(&importers).copied());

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
        imports: reached_paths(&imports, result),
        importers: reached_paths(&importers, result),
    })
}

/// BFS direction selector.
enum Direction {
    Forward,
    Reverse,
}

type EdgeKey = (FileId, FileId, String, Option<String>, Vec<String>);

/// Shared state of the two BFS passes.
///
/// Each pass expands its own set of files. The passes share only the edge
/// list, which holds each edge once.
struct Walk<'a> {
    result: &'a GraphBuildResult,
    root: &'a Path,
    structural_filter: &'a StructuralFilter,
    max_depth: Option<usize>,
    collected_edges: &'a mut Vec<CollectedEdge>,
    seen_edges: HashSet<EdgeKey>,
}

/// Runs BFS in one direction, collecting newly discovered nodes and edges.
///
/// Returns the files that the direction reached, in discovery order, without
/// `start`. A file that both directions reach appears in both results.
fn bfs_direction(start: FileId, walk: &mut Walk<'_>, direction: Direction) -> Vec<FileId> {
    let result = walk.result;
    let mut reached: Vec<FileId> = Vec::new();
    let mut expanded: HashSet<FileId> = HashSet::new();
    expanded.insert(start);
    let mut queue: VecDeque<(FileId, usize)> = VecDeque::new();
    queue.push_back((start, 0));

    while let Some((current, depth)) = queue.pop_front() {
        if walk.max_depth.is_some_and(|max| depth >= max) {
            continue;
        }
        let edges: Vec<&FileEdge> = match direction {
            Direction::Forward => result.graph.imports(current).collect(),
            Direction::Reverse => result.graph.imported_by(current).collect(),
        };

        for edge in edges {
            if !should_follow_edge(edge, walk.structural_filter) {
                continue;
            }

            let (from_id, to_id) = (edge.from, edge.to);

            let neighbor = match direction {
                Direction::Forward => edge.to,
                Direction::Reverse => edge.from,
            };

            // Collect edge metadata.
            let kind_str = edge_kind_str(edge.kind, edge.is_type_only).to_string();
            let raw_specifier = edge
                .raw_specifier
                .map(|ms| ms.resolve(&result.interner).to_string());

            let symbols: Vec<String> = edge
                .symbol_flow
                .as_ref()
                .map(|f| {
                    f.names
                        .iter()
                        .map(|sym| sym.resolve(&result.interner).to_string())
                        .collect()
                })
                .unwrap_or_default();

            if walk.seen_edges.insert((
                from_id,
                to_id,
                kind_str.clone(),
                raw_specifier.clone(),
                symbols.clone(),
            )) {
                let from_path = resolve_path(from_id, result, walk.root);
                let to_path = resolve_path(to_id, result, walk.root);

                walk.collected_edges.push((
                    from_id,
                    from_path,
                    to_path,
                    kind_str,
                    edge.is_type_only,
                    symbols,
                    raw_specifier,
                ));
            }

            if expanded.insert(neighbor) {
                reached.push(neighbor);
                queue.push_back((neighbor, depth + 1));
            }
        }
    }

    reached
}

/// Maps reached file ids to git-root-relative paths of graph nodes.
fn reached_paths(reached: &[FileId], result: &GraphBuildResult) -> Vec<String> {
    reached
        .iter()
        .filter_map(|&fid| Some(result.graph.node(fid)?.path.as_str().to_owned()))
        .collect()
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
        EdgeKind::Dynamic => "Dynamic",
        EdgeKind::SideEffect => "SideEffect",
        EdgeKind::PluginDeclaration => "PluginDeclaration",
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
