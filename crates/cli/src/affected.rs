//! Output types for the `affected` sub-command.
//!
//! Defines [`AffectedData`] and [`AffectedFiles`], the JSON payload emitted
//! inside a [`CliResponse`](crate::output::CliResponse) when the affected-set
//! computation succeeds. The `AffectedFiles` enum supports both plain path
//! lists (default) and annotated entries with import chains (`--explain`).

use serde::Serialize;

use crate::explain::AffectedFileEntry;

/// The `files` field of the affected response, supporting both plain and
/// annotated output modes.
///
/// Uses `#[serde(untagged)]` so the JSON representation is either a plain
/// array of strings (`Simple`) or an array of annotated objects (`Explained`),
/// without any wrapper key.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum AffectedFiles {
    /// Plain list of root-relative paths (default mode).
    Simple(Vec<String>),
    /// Annotated list with reason and via chain (`--explain` mode).
    Explained(Vec<AffectedFileEntry>),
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
    /// When `--explain` is set, contains annotated entries with reason and via chain.
    pub files: AffectedFiles,
    /// Subset of affected files that are test files (e.g. `*.test.ts`, `*.spec.ts`).
    pub test_files: Vec<String>,
    /// Files that were directly changed (the seed set passed to `--changed`).
    pub changed_files: Vec<String>,
    /// External packages that changed (derived from lockfile diff, if any).
    pub changed_packages: Vec<String>,
    /// Total number of file nodes in the import graph.
    pub node_count: usize,
    /// Total number of directed edges in the import graph.
    pub edge_count: usize,
}
