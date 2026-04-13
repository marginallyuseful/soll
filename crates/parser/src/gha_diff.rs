//! Structural diff for GitHub Actions workflow files.
//!
//! Computes per-job content hashes and diffs them between two versions
//! of a workflow file. Follows the lockfile pattern: parse both versions,
//! hash deterministically, diff the hash maps.
//!
//! The hash for each job combines the workflow-level shared keys (`on`, `env`,
//! `permissions`, `concurrency`, `defaults`) with the job's own YAML subtree,
//! so a change to a shared key invalidates all jobs while an isolated job
//! change only invalidates that job.

use std::collections::{HashMap, HashSet};

use crate::gha::{canonicalize_shared_keys, canonicalize_yaml_value};

/// Returns the set of all job keys defined in a workflow YAML string.
///
/// Parses the YAML and extracts keys from the `jobs:` mapping. Returns an
/// empty set when the input is not valid YAML or has no `jobs` mapping.
///
/// Used by the CLI pipeline as a fallback when no base ref is available for
/// structural diffing: all jobs are treated as changed.
pub fn all_workflow_job_keys(source: &str) -> HashSet<String> {
    let yaml: serde_yaml::Value = match serde_yaml::from_str(source) {
        Ok(v) => v,
        Err(_) => return HashSet::new(),
    };

    let jobs = match yaml.get("jobs").and_then(|j| j.as_mapping()) {
        Some(j) => j,
        None => return HashSet::new(),
    };

    jobs.keys()
        .filter_map(|k| k.as_str().map(|s| s.to_string()))
        .collect()
}

/// Computes the set of job keys whose content changed between two workflow
/// YAML strings.
///
/// A job is "changed" if:
/// - It was added (present in `new` but not `old`)
/// - It was removed (present in `old` but not `new`)
/// - Its content hash differs (shared keys + job subtree)
///
/// Returns an empty set when both YAMLs are semantically identical.
/// Returns all job keys from the parseable version when one side is
/// unparseable.
pub fn diff_workflow_jobs(old: &str, new: &str) -> HashSet<String> {
    let old_hashes = compute_job_hashes(old);
    let new_hashes = compute_job_hashes(new);

    let mut changed = HashSet::new();

    // Jobs removed or modified.
    for (key, old_hash) in &old_hashes {
        match new_hashes.get(key) {
            Some(new_hash) if new_hash == old_hash => {}
            Some(_) => {
                changed.insert(key.clone());
            }
            None => {
                changed.insert(key.clone());
            }
        }
    }

    // Jobs added.
    for key in new_hashes.keys() {
        if !old_hashes.contains_key(key) {
            changed.insert(key.clone());
        }
    }

    changed
}

/// A 32-byte BLAKE3 hash wrapping array used for per-job content comparison.
///
/// Equality is derived so two `JobHash` values are equal iff their underlying
/// byte arrays match. This avoids leaking the raw byte array into comparison
/// call sites.
#[derive(PartialEq, Eq)]
struct JobHash([u8; 32]);

/// Parses `source` as a workflow YAML and returns a map from job key to its
/// content hash.
///
/// The content hash for each job is BLAKE3 over the concatenation of:
/// 1. Canonical bytes for the workflow-level shared keys (`on`, `env`, etc.)
/// 2. Canonical bytes for the job's own YAML subtree
///
/// Returns an empty map when `source` is not valid YAML or has no `jobs` mapping.
fn compute_job_hashes(source: &str) -> HashMap<String, JobHash> {
    let yaml: serde_yaml::Value = match serde_yaml::from_str(source) {
        Ok(v) => v,
        Err(_) => return HashMap::new(),
    };

    let jobs = match yaml.get("jobs").and_then(|j| j.as_mapping()) {
        Some(j) => j,
        None => return HashMap::new(),
    };

    let shared_canonical = canonicalize_shared_keys(&yaml);
    let mut hashes = HashMap::with_capacity(jobs.len());

    for (key, job_value) in jobs {
        if let Some(job_key) = key.as_str() {
            let job_canonical = canonicalize_yaml_value(job_value);
            let mut input = shared_canonical.clone();
            input.extend_from_slice(&job_canonical);
            let hash = blake3::hash(&input);
            hashes.insert(job_key.to_string(), JobHash(*hash.as_bytes()));
        }
    }

    hashes
}
