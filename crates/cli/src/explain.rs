//! Explain-aware BFS over the reverse import graph.
//!
//! This module provides [`explain_affected`], which computes the affected set
//! from a set of changed files and/or changed external packages, annotating
//! every result with the reason it was included and the full import chain
//! (the "via" path) from the changed seed to the affected file.
//!
//! Unlike [`soll_graph::AffectedSet::compute`], this BFS records full
//! path metadata so the CLI can surface human-readable explanations of *why*
//! each file is affected.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use serde::Serialize;
use soll_core::path::RootRelativePath;
use soll_core::{FileId, Interner};
use soll_graph::reducer::builtins::vitest_factory_mock::EXCLUDED_EDGES;
use soll_graph::ImportGraph;

/// The reason a file appears in the affected set.
///
/// Used in the `--explain` output to tell the user *why* a file was included.
/// The `tag = "reason"` attribute means `reason` is serialized as a key, and
/// the variant determines the value (`"changed"`, `"imports"`, `"package"`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "reason")]
pub enum AffectedReason {
    /// The file is directly in the changed set (e.g. `git diff` output).
    Changed,
    /// The file transitively imports one or more changed source files.
    ///
    /// `via` is the full path from the changed seed to this file's immediate
    /// predecessor in the import graph (shortest BFS path). When `depth` is
    /// set, `via` is truncated to the last `depth` entries (closest hops).
    Imports { via: Vec<String> },
    /// The file imports a changed external package (e.g. from `node_modules/`).
    ///
    /// `via` contains the package name(s) that triggered inclusion.
    Package { via: Vec<String> },
}

/// Runs an explain-aware BFS over the reverse import graph.
///
/// Returns one `(FileId, AffectedReason)` pair per affected file, recording
/// the full shortest import chain from the changed seed to each dependent file.
/// The caller assembles the final `AffectedFileEntry` by combining the reason
/// with the graph node's path and annotations.
///
/// # Parameters
///
/// - `changed_file_ids`: source file IDs that changed directly.
/// - `changed_packages`: external package names whose composite hash changed.
/// - `graph`: the fully-constructed import graph with reverse edges.
/// - `interner`: the string interner used to resolve [`FileId`]s to paths when
///   a node is absent from the graph (fallback only).
/// - `root`: the workspace root. Used only as a fallback when a `FileId` has no
///   corresponding graph node and the path must be reconstructed from the interner.
/// - `depth`: when `Some(n)`, truncates each `via` chain to the last `n`
///   entries (the `n` hops closest to the affected file). `Some(0)` yields
///   empty `via` slices. `None` returns the full chain.
///
/// # Algorithm
///
/// 1. Seed the BFS queue with all directly-changed files (reason: `Changed`).
/// 2. For each node dequeued, walk its reverse edges (`imported_by`) to find
///    files that import it. Each newly-discovered dependent inherits the seed's
///    chain extended by the current node's path.
/// 3. First-visit wins (BFS guarantees the shortest path).
/// 4. Package-triggered files: scan all source nodes for edges to changed
///    packages via [`ImportGraph::files_importing_external`]; add them with
///    reason `Package` if not already discovered as changed/imports.
pub fn explain_affected(
    changed_file_ids: &[FileId],
    changed_packages: &HashSet<String>,
    graph: &ImportGraph,
    interner: &Interner,
    root: &Path,
    depth: Option<usize>,
) -> Vec<(FileId, AffectedReason)> {
    // Maps each discovered FileId -> the BFS path from the seed to its predecessor.
    // The path vec does NOT include the file itself; for seeds it is empty.
    let mut chains: HashMap<FileId, Vec<FileId>> = HashMap::new();

    // Tracks which FileIds are package-triggered (reason = Package).
    let mut package_triggered: HashMap<FileId, Vec<String>> = HashMap::new();

    let mut queue: VecDeque<FileId> = VecDeque::new();

    // Seed with directly-changed files.
    for &fid in changed_file_ids {
        if chains.insert(fid, Vec::new()).is_none() {
            queue.push_back(fid);
        }
    }

    // BFS over reverse edges.
    while let Some(current) = queue.pop_front() {
        let current_chain = chains[&current].clone();
        // Build the chain for dependents: parent_chain + current node.
        let mut child_chain = current_chain;
        child_chain.push(current);

        for edge in graph.imported_by(current) {
            let dependent = edge.from;
            if let std::collections::hash_map::Entry::Vacant(e) = chains.entry(dependent) {
                e.insert(child_chain.clone());
                queue.push_back(dependent);
            }
        }
    }

    // Handle package-triggered files: files that import a changed external package
    // but haven't already been discovered as changed/imports.
    for pkg_name in changed_packages {
        for &file_id in graph.files_importing_external(pkg_name) {
            if let std::collections::hash_map::Entry::Vacant(e) = chains.entry(file_id) {
                // Mark as package-triggered. May be triggered by multiple packages.
                package_triggered
                    .entry(file_id)
                    .or_default()
                    .push(pkg_name.clone());
                // Also seed subsequent BFS from this file so its dependents are included.
                e.insert(Vec::new());
                queue.push_back(file_id);
            }
        }
    }

    // Run a second BFS pass for package-triggered seeds (if any were added).
    while let Some(current) = queue.pop_front() {
        let current_chain = chains[&current].clone();
        let mut child_chain = current_chain;
        child_chain.push(current);

        for edge in graph.imported_by(current) {
            let dependent = edge.from;
            if let std::collections::hash_map::Entry::Vacant(e) = chains.entry(dependent) {
                e.insert(child_chain.clone());
                queue.push_back(dependent);
            }
        }
    }

    // Build the output entries.
    let mut entries: Vec<(FileId, AffectedReason)> = Vec::with_capacity(chains.len());

    for (file_id, chain) in &chains {
        let reason = if package_triggered.contains_key(file_id) && chain.is_empty() {
            // Directly triggered by a package change.
            let pkgs = package_triggered[file_id].clone();
            AffectedReason::Package { via: pkgs }
        } else if chain.is_empty() {
            // Directly changed (not package-triggered).
            AffectedReason::Changed
        } else {
            // Transitively affected via import chain.
            let full_via: Vec<String> = chain
                .iter()
                .map(|&fid| resolve_path(fid, graph, interner, root))
                .collect();

            let truncated = apply_depth(full_via, depth);
            AffectedReason::Imports { via: truncated }
        };

        entries.push((*file_id, reason));
    }

    // Package-triggered files that are also transitively affected by source
    // changes (chain is non-empty but also in package_triggered) are already
    // classified as Imports; we do not override them.

    entries
}

/// Resolves a [`FileId`] to a git-root-relative path string.
///
/// Returns the node's `path` field directly when the node is present -- this is
/// already a `RootRelativePath` so no stripping is required. Falls back to
/// reconstructing a root-relative path from the raw interned string when the
/// node is absent from the graph.
pub fn resolve_path(
    file_id: FileId,
    graph: &ImportGraph,
    interner: &Interner,
    root: &Path,
) -> String {
    if let Some(node) = graph.node(file_id) {
        return node.path.as_str().to_owned();
    }
    // Fallback: the node is absent (e.g. an unresolved placeholder FileId).
    // Attempt to derive a root-relative path from the raw interned string.
    let abs_path = std::path::PathBuf::from(file_id.resolve(interner));
    RootRelativePath::from_absolute(&abs_path, root)
        .map(|r| r.as_str().to_owned())
        .unwrap_or_else(|| abs_path.to_string_lossy().into_owned())
}

/// Applies optional depth truncation to a `via` chain.
///
/// When `depth` is `Some(n)`, returns the last `n` entries of `via` (the
/// `n` hops closest to the affected file). When `depth` is `None`, returns
/// the full chain unchanged.
fn apply_depth(via: Vec<String>, depth: Option<usize>) -> Vec<String> {
    match depth {
        None => via,
        Some(n) => {
            let len = via.len();
            if n >= len {
                via
            } else {
                via.into_iter().skip(len - n).collect()
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcludedEdgeEntry {
    pub from: String,
    pub to: String,
    pub specifier: String,
    pub reason: String,
}

pub fn excluded_edges(graph: &ImportGraph, selected: &HashSet<&str>) -> Vec<ExcludedEdgeEntry> {
    let mut entries: Vec<ExcludedEdgeEntry> = graph
        .nodes()
        .flat_map(|node| {
            node.annotations
                .get(&EXCLUDED_EDGES)
                .unwrap_or_default()
                .into_iter()
                .filter(|edge| selected.contains(edge.to.as_str()))
                .map(|edge| ExcludedEdgeEntry {
                    from: node.path.as_str().to_owned(),
                    to: edge.to,
                    specifier: edge.specifier,
                    reason: edge.reason,
                })
        })
        .collect();
    entries.sort_unstable();
    entries
}
