//! GitHub Actions annotation types for CI job metadata.
//!
//! Provides the [`GhaJobInfo`] annotation type and typed annotation key
//! constants ([`GHA_JOB`], [`GHA_JOB_HASHES`], etc.). These are used by the
//! GHA parser to annotate workflow file nodes so downstream consumers (CLI
//! output, scope action) can extract per-job metadata from workflow graph nodes.

use std::collections::{HashMap, HashSet};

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

pub const GHA_RUN_TOKENS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("gha.run_tokens", TypeTag::VecString);

pub const GHA_RUN_NAMED: AnnotationKey<Vec<String>> =
    AnnotationKey::new("gha.run_named", TypeTag::VecString);

pub const GHA_RUN_NODE: AnnotationKey<Vec<String>> =
    AnnotationKey::new("gha.run_node", TypeTag::VecString);

pub const GHA_RUN_UNKNOWN_DIRECTORY: AnnotationKey<Vec<String>> =
    AnnotationKey::new("gha.run_unknown_directory", TypeTag::VecString);

pub const NODE_EXTENSIONS: [&str; 3] = ["js", "json", "node"];

pub fn node_extension_candidates(path: &str) -> Vec<String> {
    if path.is_empty() {
        return Vec::new();
    }
    NODE_EXTENSIONS
        .iter()
        .map(|extension| format!("{path}.{extension}"))
        .collect()
}

pub fn node_index_candidates(path: &str) -> Vec<String> {
    NODE_EXTENSIONS
        .iter()
        .map(|extension| {
            if path.is_empty() {
                format!("index.{extension}")
            } else {
                format!("{path}/index.{extension}")
            }
        })
        .collect()
}

pub fn node_script_candidates(path: &str, folder_only: bool) -> Vec<String> {
    let by_extension = if folder_only {
        Vec::new()
    } else {
        node_extension_candidates(path)
    };
    by_extension
        .into_iter()
        .chain(node_index_candidates(path))
        .collect()
}

pub fn node_main_candidates(folder: &str, main: &str) -> Vec<String> {
    let mut segments: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in main.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if segments.pop().is_none() {
                    return Vec::new();
                }
            }
            name => segments.push(name),
        }
    }
    if segments.is_empty() {
        return Vec::new();
    }
    let target = segments.join("/");
    let mut candidates = vec![target.clone()];
    candidates.extend(node_script_candidates(&target, false));
    candidates
}

pub fn node_main_field(package_json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(package_json).ok()?;
    let main = value.get("main")?.as_str()?;
    (!main.is_empty()).then(|| main.to_owned())
}

pub fn jobs_with_affected_imports(
    import_paths: &[&str],
    job_uses: &HashMap<String, Vec<String>>,
    node_runs: &HashSet<String>,
    mut read_manifest: impl FnMut(&str) -> Option<String>,
) -> HashSet<String> {
    let mut jobs = HashSet::new();
    if import_paths.is_empty() {
        return jobs;
    }
    for (job_key, uses) in job_uses {
        let exact: HashSet<&str> = uses.iter().map(String::as_str).collect();
        let folders: Vec<&str> = uses
            .iter()
            .map(String::as_str)
            .filter(|entry| node_runs.contains(*entry))
            .collect();
        let folder_set: HashSet<&str> = folders.iter().copied().collect();
        let mut main_files = HashSet::new();
        for folder in &folders {
            let folder = if *folder == "." { "" } else { folder };
            let manifest = if folder.is_empty() {
                "package.json".to_owned()
            } else {
                format!("{folder}/package.json")
            };
            if let Some(main) = read_manifest(&manifest).and_then(|text| node_main_field(&text)) {
                main_files.extend(node_main_candidates(folder, &main));
            }
        }
        let affected = import_paths.iter().any(|path| {
            exact.contains(path)
                || main_files.contains(*path)
                || folder_set.contains("")
                || path
                    .match_indices('/')
                    .any(|(slash, _)| folder_set.contains(&path[..slash]))
        });
        if affected {
            jobs.insert(job_key.clone());
        }
    }
    jobs
}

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
