//! Output types and logic for the `affected` sub-command.
//!
//! Defines [`AffectedData`], the JSON payload emitted inside a
//! [`CliResponse`](crate::output::CliResponse) when the affected-set
//! computation succeeds.

use serde::Serialize;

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
    pub files: Vec<String>,
    /// Subset of `files` that are test files (e.g. `*.test.ts`, `*.spec.ts`).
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
