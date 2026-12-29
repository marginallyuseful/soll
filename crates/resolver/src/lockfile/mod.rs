//! Lockfile-based dependency index construction.
//!
//! This module bridges the [`soll_lockfile`] crate (which handles raw
//! parsing of npm, pnpm, yarn classic, yarn berry, and bun lockfile formats)
//! with the [`DependencyIndex`] trait used by the `PackageManagerReducer`.
//!
//! The primary entry points are:
//!
//! - [`load_dependency_index`] — auto-detects the lockfile in a project root
//!   and returns a populated [`LockfileDependencyIndex`].
//! - [`lockfile_content_hash`] — returns an xxHash3-64 digest of the lockfile
//!   for cache invalidation.
//! - [`parsed_lockfile_to_index`] — converts an already-parsed lockfile into
//!   a dependency index.

pub mod npm;
pub mod pnpm;
pub mod yarn1;
pub mod yarn_berry;

use std::path::Path;

use soll_core::vfs::Vfs;
use soll_lockfile::parser::{parser_for_path, LockfileParser};
use soll_lockfile::LockfileError;
use xxhash_rust::xxh3::xxh3_64;

use crate::dependency_index::{ExternalDependency, LockfileDependencyIndex};

/// Lockfile filenames checked in priority order during auto-detection.
///
/// pnpm is checked first because `pnpm-lock.yaml` is unambiguous. `yarn.lock`
/// is checked last because it requires content probing to distinguish v1 from
/// berry. `package-lock.json` sits in the middle.
const LOCKFILE_NAMES: &[&str] = &[
    "pnpm-lock.yaml",
    "package-lock.json",
    "yarn.lock",
    "bun.lock",
];

/// Auto-detects the project lockfile and returns a populated dependency index.
///
/// Scans `root` for known lockfile filenames in priority order (see
/// [`LOCKFILE_NAMES`]). The first lockfile found is read via `vfs`, parsed
/// by the appropriate backend from [`soll_lockfile`], and converted
/// into a [`LockfileDependencyIndex`].
///
/// Returns `Ok(None)` if no lockfile is found in `root`.
/// Returns `Err` if a lockfile is found but cannot be parsed.
pub fn load_dependency_index(
    root: &Path,
    vfs: &dyn Vfs,
) -> Result<Option<LockfileDependencyIndex>, LockfileError> {
    for &filename in LOCKFILE_NAMES {
        let lockfile_path = root.join(filename);
        let content = match vfs.read_to_string(&lockfile_path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        // For yarn.lock, detect berry format and use the appropriate parser.
        let parser: Box<dyn LockfileParser> = if filename == "yarn.lock" {
            if soll_lockfile::parsers::yarn_berry::is_berry(&content) {
                Box::new(soll_lockfile::parsers::yarn_berry::YarnBerryParser)
            } else {
                parser_for_path(&lockfile_path)
                    .expect("yarn.lock should be recognized by parser_for_path")
            }
        } else {
            match parser_for_path(&lockfile_path) {
                Some(p) => p,
                None => continue,
            }
        };

        let parsed = parser.parse(&content)?;
        return Ok(Some(parsed_lockfile_to_index(&parsed)));
    }

    Ok(None)
}

/// Returns the xxHash3-64 digest of the first lockfile found in `root`.
///
/// Used for cache invalidation: when the lockfile content changes, the
/// hash changes, invalidating cached graph data that depends on dependency
/// resolution.
///
/// Returns `None` if no lockfile is found.
pub fn lockfile_content_hash(root: &Path, vfs: &dyn Vfs) -> Option<[u8; 8]> {
    for &filename in LOCKFILE_NAMES {
        let lockfile_path = root.join(filename);
        if let Ok(content) = vfs.read_to_string(&lockfile_path) {
            return Some(xxh3_64(content.as_bytes()).to_le_bytes());
        }
    }
    None
}

/// Converts a [`ParsedLockfile`] into a [`LockfileDependencyIndex`].
///
/// Iterates all package snapshots and inserts each as an [`ExternalDependency`].
/// Duplicate package names (possible in some lockfile formats) are resolved
/// by last-write-wins in sorted key order.
pub fn parsed_lockfile_to_index(parsed: &soll_lockfile::ParsedLockfile) -> LockfileDependencyIndex {
    let mut index = LockfileDependencyIndex::new();
    let mut keys: Vec<&String> = parsed.packages.keys().collect();
    keys.sort_unstable();
    for snapshot in keys.into_iter().map(|key| &parsed.packages[key]) {
        index.insert(ExternalDependency {
            package_name: snapshot.name.clone(),
            version: snapshot.version.clone(),
        });
    }
    index
}
