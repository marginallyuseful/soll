//! GitHub Actions annotation types for virtual CI job nodes.
//!
//! Provides the [`GhaJobInfo`] annotation type and its key constant
//! [`GHA_JOB_KEY`]. These are used by the GHA parser to tag virtual
//! job nodes so downstream consumers (CLI output, scope action) can
//! distinguish CI jobs from regular source files.

use serde::{Deserialize, Serialize};

/// Annotation key for GitHub Actions job nodes.
///
/// Used with [`Annotations::set_json`] to store [`GhaJobInfo`] on virtual
/// job nodes in the import graph. Consumers check `annotations.has(GHA_JOB_KEY)`
/// to identify CI job nodes.
pub const GHA_JOB_KEY: &str = "gha.job";

/// Metadata for a virtual GitHub Actions job node.
///
/// Stored as a JSON-serialized annotation on virtual `FileNode`s that represent
/// individual jobs within a workflow file. The scope action reads `job_key` to
/// map affected graph nodes to CI job flags, and `needs` to trace job
/// dependencies backwards (ensuring upstream jobs run when a downstream job
/// is triggered).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhaJobInfo {
    /// The job key as defined in the workflow YAML (e.g., `"build-cli"`).
    pub job_key: String,
    /// The workflow file path relative to repo root (e.g., `".github/workflows/ci.yml"`).
    pub workflow: String,
    /// Direct `needs:` dependencies from the workflow YAML (e.g., `["scope", "build-napi"]`).
    /// Empty when the job has no dependencies.
    pub needs: Vec<String>,
}
