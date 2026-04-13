//! Output types for the `affected` sub-command.
//!
//! Defines [`AffectedData`] and [`AffectedFileEntry`], the JSON payload emitted
//! inside a [`CliResponse`](crate::output::CliResponse) when the affected-set
//! computation succeeds. Both `files` and `changedFiles` always
//! use the annotated [`AffectedFileEntry`] type, enabling consumers to
//! detect annotation-bearing nodes (e.g. GHA job nodes) without `--explain`.

use std::collections::HashMap;

use serde::Serialize;

use crate::explain::AffectedReason;

/// A single entry in the affected or changed file set.
///
/// Always carries the file path and an annotations map extracted from the
/// graph node. When `--explain` is active, the optional `reason` field is
/// populated with the BFS-derived reason and via chain.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AffectedFileEntry {
    /// Git-root-relative path to the file (or virtual node path).
    pub path: String,
    /// Key-value annotations from the graph node, serialized as JSON values.
    ///
    /// Annotations stored via `set_json` appear as structured objects;
    /// annotations stored via postcard `set` that cannot be deserialized
    /// as `serde_json::Value` are omitted.
    pub annotations: HashMap<String, serde_json::Value>,
    /// Why this file is in the affected set (only present with `--explain`).
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub reason: Option<AffectedReason>,
}

/// The JSON payload for the `affected` sub-command.
///
/// Wraps all affected-set information in a flat, camelCase structure so that
/// downstream tooling (CI scripts, IDE plugins, Jest adapter) can consume it
/// without additional transformation.
///
/// Emitted inside [`CliResponse<AffectedData>`](crate::output::CliResponse).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AffectedData {
    /// All affected file paths (changed + transitive dependents), git-root-relative.
    /// Each entry carries annotations and, when `--explain` is set, a reason.
    pub files: Vec<AffectedFileEntry>,
    /// Files that were directly changed (the seed set passed to `--changed`).
    /// Each entry carries annotations from the graph node (if present).
    pub changed_files: Vec<AffectedFileEntry>,
    /// External packages that changed (derived from lockfile diff, if any).
    pub changed_packages: Vec<String>,
    /// Total number of file nodes in the import graph.
    pub node_count: usize,
    /// Total number of directed edges in the import graph.
    pub edge_count: usize,
    /// Annotations from all virtual nodes in the graph (e.g. CI job nodes).
    ///
    /// Always included regardless of affected status, so consumers can derive
    /// cross-node relationships (like workflow job dependencies) even when no
    /// virtual nodes are in the affected set.
    pub virtual_nodes: Vec<VirtualNodeEntry>,
}

/// A virtual node's path and annotations, independent of affected status.
///
/// Lightweight entry for the `virtualNodes` section — carries the node path
/// and its annotations but no reason/explain data.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualNodeEntry {
    /// The virtual node path (e.g., `.github/workflows/ci.yml#build-cli`).
    pub path: String,
    /// Key-value annotations from the graph node.
    pub annotations: HashMap<String, serde_json::Value>,
}
