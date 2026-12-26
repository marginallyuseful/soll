//! GitHub Actions annotation types for CI job metadata.
//!
//! Provides the [`GhaJobInfo`] annotation type and typed annotation key
//! constants ([`GHA_JOB`], [`GHA_JOB_HASHES`], etc.). These are used by the
//! GHA parser to annotate workflow file nodes so downstream consumers (CLI
//! output, scope action) can extract per-job metadata from workflow graph nodes.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::annotations::{AnnotationKey, TypeTag};

/// Typed annotation key for GitHub Actions job nodes.
///
/// Used with [`Annotations::set`] to store [`GhaJobInfo`] on workflow
/// file nodes in the import graph. Consumers check `annotations.has(&GHA_JOB)`
/// to identify CI job nodes.
pub const GHA_JOB: AnnotationKey<GhaJobInfo> = AnnotationKey::new("gha.job", TypeTag::GhaJobInfo);

/// Typed annotation key for per-job content hashes on workflow files.
///
/// Value type: `HashMap<String, Vec<u8>>`, where each key is a job key
/// (e.g. `"build-cli"`) and each value is the BLAKE3 hash of that job's
/// YAML content. Used by the affected-set computation to detect which jobs changed
/// between graph snapshots, enabling fine-grained incremental invalidation.
pub const GHA_JOB_HASHES: AnnotationKey<HashMap<String, Vec<u8>>> =
    AnnotationKey::new("gha.job_hashes", TypeTag::HashMapStringVecU8);

/// Typed annotation key for the job dependency graph on workflow files.
///
/// Value type: `HashMap<String, Vec<String>>`, where each key is a job key
/// and each value is the list of job keys that job directly depends on via
/// `needs:`. Used by downstream consumers to traverse the dependency graph
/// backwards and ensure upstream jobs are scheduled when a downstream job
/// is triggered.
pub const GHA_NEEDS_GRAPH: AnnotationKey<HashMap<String, Vec<String>>> =
    AnnotationKey::new("gha.needs_graph", TypeTag::HashMapStringVecString);

/// Typed annotation key for per-job action/workflow references on workflow files.
///
/// Value type: `HashMap<String, Vec<String>>`, where each key is a job key
/// and each value is the list of local action or reusable workflow paths
/// referenced by that job (e.g. `".github/actions/mise/action.yml"`).
/// Used by the scope action to map file changes to the jobs that consume them.
pub const GHA_JOB_USES: AnnotationKey<HashMap<String, Vec<String>>> =
    AnnotationKey::new("gha.job_uses", TypeTag::HashMapStringVecString);

/// Typed annotation key for the specifiers that only a `run:` command names.
///
/// A `uses:` reference with the same specifier is not in the list. The graph
/// build drops these imports when the `gha` plugin is off.
pub const GHA_RUN_TOKENS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("gha.run_tokens", TypeTag::VecString);

/// Typed annotation key for the run tokens that name a script on purpose.
///
/// The list has the tokens that start with `./` as a command word and the script
/// argument of `bash`, `sh`, `node` and `python`. It is a subset of [`GHA_RUN_TOKENS`].
pub const GHA_RUN_NAMED: AnnotationKey<Vec<String>> =
    AnnotationKey::new("gha.run_named", TypeTag::VecString);

/// Typed annotation key for all jobs metadata on workflow files.
///
/// Value type: `Vec<GhaJobInfo>`, containing full metadata for every job
/// in the workflow (job key, workflow path, needs). Consumers use this to
/// enumerate jobs and their relationships without parsing YAML.
pub const GHA_ALL_JOBS: AnnotationKey<Vec<GhaJobInfo>> =
    AnnotationKey::new("gha.all_jobs", TypeTag::VecGhaJobInfo);

/// Typed annotation key for the fully expanded set of affected CI job keys.
///
/// Value type: `Vec<String>`, listing every job key that must run given a
/// particular set of file changes. This is the final output of the affected-set
/// computation for CI: the union of directly-affected jobs and all their
/// transitive `needs:` dependencies. Written by the CLI and consumed by the
/// scope action to drive workflow filtering.
pub const GHA_AFFECTED_JOBS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("gha.affected_jobs", TypeTag::VecString);

/// Metadata for a GitHub Actions job within a workflow file.
///
/// Stored as a postcard-serialized annotation on the workflow `FileNode`.
/// The scope action reads `job_key` to map affected workflow nodes to CI
/// job flags, and `needs` to trace job dependencies backwards (ensuring
/// upstream jobs run when a downstream job is triggered).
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

impl crate::annotations::OrderedPayload for GhaJobInfo {}
