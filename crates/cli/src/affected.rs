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
    /// Git-root-relative path to the file.
    pub path: String,
    /// Key-value annotations from the graph node, converted to JSON values.
    ///
    /// Postcard-encoded annotations are deserialized as common types
    /// (HashMap, String, bool, Vec) and converted to JSON. Entries that
    /// cannot be deserialized are omitted.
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
    /// Conservative-deopt records for manifest changes that could not be
    /// diffed precisely (F-1). Empty when no changed path was a manifest,
    /// or every manifest change was diffed precisely.
    pub deopts: Vec<DeoptInfo>,
    /// Changed Bazel files, sorted by path and unique. Present for every
    /// task. With `--task test` a Bazel file has no deopt and selects only
    /// the files with a graph edge to it; this list is where the file shows
    /// up.
    pub bazel_changes: Vec<BazelChangeInfo>,
}

/// A JSON-serializable changed Bazel file.
///
/// Mirrors [`soll_lockfile::manifest::BazelChange`] with the kind as a plain
/// string: `"build"`, `"workspace"` or `"macro"`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BazelChangeInfo {
    /// The repo-relative path of the changed file.
    pub path: String,
    /// `"build"`, `"workspace"` or `"macro"`.
    pub kind: &'static str,
    /// The Bazel package directory relative to the repository root, without
    /// a leading `//` and without a trailing `/`. Empty for the root.
    pub package: String,
}

impl From<&soll_lockfile::manifest::BazelChange> for BazelChangeInfo {
    fn from(change: &soll_lockfile::manifest::BazelChange) -> Self {
        BazelChangeInfo {
            path: change.path.clone(),
            kind: change.kind.as_str(),
            package: change.package.clone(),
        }
    }
}

/// A JSON-serializable conservative-deopt record.
///
/// Mirrors [`soll_lockfile::manifest::Deopt`], flattening `DeoptScope` into
/// a plain string (`"workspace"` or `"package:<prefix>"`) so consumers
/// don't need a tagged-enum deserializer.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeoptInfo {
    /// Human-readable reason the manifest could not be diffed precisely.
    pub reason: String,
    /// The repo-relative path of the manifest that triggered the deopt.
    pub path: String,
    /// `"workspace"` or `"package:<prefix>"`.
    pub scope: String,
    /// `true` iff the change was still handled precisely (always `false` for
    /// records constructed from a [`Deopt`](soll_lockfile::manifest::Deopt)).
    pub precise: bool,
}

impl From<&soll_lockfile::manifest::Deopt> for DeoptInfo {
    fn from(deopt: &soll_lockfile::manifest::Deopt) -> Self {
        let scope = match &deopt.scope {
            soll_lockfile::manifest::DeoptScope::Workspace => "workspace".to_string(),
            soll_lockfile::manifest::DeoptScope::Package(prefix) => format!("package:{prefix}"),
            soll_lockfile::manifest::DeoptScope::BazelPackage(dir) => {
                format!("bazel-package:{dir}")
            }
        };
        DeoptInfo {
            reason: deopt.reason.clone(),
            path: deopt.path.clone(),
            scope,
            precise: deopt.precise,
        }
    }
}
