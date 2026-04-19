//! GitHub Actions annotation types for virtual CI job nodes.
//!
//! Provides the [`GhaJobInfo`] annotation type and its key constant
//! [`GHA_JOB_KEY`]. These are used by the GHA parser to tag virtual
//! job nodes so downstream consumers (CLI output, scope action) can
//! distinguish CI jobs from regular source files.

use serde::{Deserialize, Serialize};

/// Annotation key for GitHub Actions job nodes.
///
/// Used with [`Annotations::set`] to store [`GhaJobInfo`] on virtual
/// job nodes in the import graph. Consumers check `annotations.has(GHA_JOB_KEY)`
/// to identify CI job nodes.
pub const GHA_JOB_KEY: &str = "gha.job";

/// Annotation key for per-job content hashes on workflow files.
///
/// Value type: `HashMap<String, Vec<u8>>`, where each key is a job key
/// (e.g. `"build-cli"`) and each value is the BLAKE3 hash of that job's
/// YAML content. Used by the affected-set computation to detect which jobs changed
/// between graph snapshots, enabling fine-grained incremental invalidation.
pub const GHA_JOB_HASHES_KEY: &str = "gha.job_hashes";

/// Annotation key for the job dependency graph on workflow files.
///
/// Value type: `HashMap<String, Vec<String>>`, where each key is a job key
/// and each value is the list of job keys that job directly depends on via
/// `needs:`. Used by downstream consumers to traverse the dependency graph
/// backwards and ensure upstream jobs are scheduled when a downstream job
/// is triggered.
pub const GHA_NEEDS_GRAPH_KEY: &str = "gha.needs_graph";

/// Annotation key for per-job action/workflow references on workflow files.
///
/// Value type: `HashMap<String, Vec<String>>`, where each key is a job key
/// and each value is the list of local action or reusable workflow paths
/// referenced by that job (e.g. `".github/actions/mise/action.yml"`).
/// Used by the scope action to map file changes to the jobs that consume them.
pub const GHA_JOB_USES_KEY: &str = "gha.job_uses";

/// Annotation key for all jobs metadata on workflow files.
///
/// Value type: `Vec<GhaJobInfo>`, containing full metadata for every job
/// in the workflow (job key, workflow path, needs). Consumers use this to
/// enumerate jobs and their relationships without parsing YAML.
pub const GHA_ALL_JOBS_KEY: &str = "gha.all_jobs";

/// Annotation key for the fully expanded set of affected CI job keys.
///
/// Value type: `Vec<String>`, listing every job key that must run given a
/// particular set of file changes. This is the final output of the affected-set
/// computation for CI: the union of directly-affected jobs and all their
/// transitive `needs:` dependencies. Written by the CLI and consumed by the
/// scope action to drive workflow filtering.
pub const GHA_AFFECTED_JOBS_KEY: &str = "gha.affected_jobs";

/// Metadata for a virtual GitHub Actions job node.
///
/// Stored as a postcard-serialized annotation on virtual `FileNode`s that represent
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
