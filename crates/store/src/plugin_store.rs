//! Generic plugin store for persisting plugin-contributed graph data.
//!
//! Plugins such as `BundlerReducer` and `BrowserTestReducer` contribute extra
//! nodes and edges to the import graph. This module provides a single,
//! consistent place to persist and restore that data across runs so that
//! graph construction can be incremental.
//!
//! Each plugin writes to its own isolated directory:
//! `<git-common-dir>/soll/plugins/<plugin-name>/data`
//!
//! The snapshot is serialized with postcard for compact, deterministic binary
//! output. On load, `Ok(None)` is returned when no snapshot exists yet (first
//! run), so callers can treat absence as an empty baseline without special-casing.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use soll_git_odb::GitOdb;

use crate::types::CachedAnnotation;

/// Schema version for the plugin store format.
///
/// Bump this whenever the serialized layout changes in a backwards-incompatible
/// way. Readers should reject (or ignore) data whose version does not match.
pub const PLUGIN_STORE_SCHEMA_VERSION: u32 = 1;

/// Name of the plugin snapshot that `BundlerReducer` reads.
pub const BUNDLER_SNAPSHOT: &str = "bundler";

/// Name of the plugin snapshot that `BrowserTestReducer` reads.
pub const BROWSER_TEST_SNAPSHOT: &str = "browser-test";

/// A single plugin-contributed node in the import graph.
///
/// Nodes carry a workspace-relative path (used as the graph node identity) plus
/// any annotations the plugin wants to attach. Annotations are stored as raw
/// postcard bytes so the store crate need not know the plugin's annotation types.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginNode {
    /// Workspace-relative path to the file (or virtual node) this represents.
    pub path: String,
    /// Plugin-contributed annotations in cached format.
    ///
    /// Each entry stores the annotation key and its raw postcard-serialized
    /// value bytes, reusing [`CachedAnnotation`] so the encoding is consistent
    /// with the fact-cache format.
    pub annotations: Vec<CachedAnnotation>,
}

/// A directed edge between two plugin-contributed nodes.
///
/// Both `from` and `to` are workspace-relative paths that must correspond to
/// nodes in the graph (either plugin nodes or regular source file nodes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginEdge {
    /// Workspace-relative path of the source node (the importer / parent).
    pub from: String,
    /// Workspace-relative path of the target node (the importee / child).
    pub to: String,
}

/// A complete snapshot of all nodes and edges contributed by a single plugin.
///
/// Written after each build/analysis pass and read at the start of the next
/// run to seed the graph with the plugin's previously-computed data. The
/// `schema_version` field guards against loading stale data after a format
/// change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginSnapshot {
    /// Schema version — must equal [`PLUGIN_STORE_SCHEMA_VERSION`] to be used.
    pub schema_version: u32,
    /// All nodes contributed by this plugin.
    pub nodes: Vec<PluginNode>,
    /// All directed edges contributed by this plugin.
    pub edges: Vec<PluginEdge>,
}

/// Merges a new snapshot into an existing one.
///
/// Edges are keyed by `(from, to)` and nodes by `path`. Entries of `new`
/// replace entries of `existing` with the same key. Without an existing
/// snapshot the result is a copy of `new`. The result lists nodes by path,
/// edges by `(from, to)` and the annotations of each node by key. Equal
/// content gives equal serialized bytes.
pub fn merge_snapshots(existing: Option<PluginSnapshot>, new: &PluginSnapshot) -> PluginSnapshot {
    let mut merged = match existing {
        Some(old) => {
            let mut edge_map: HashMap<(String, String), PluginEdge> = old
                .edges
                .into_iter()
                .map(|e| ((e.from.clone(), e.to.clone()), e))
                .collect();
            for edge in &new.edges {
                edge_map.insert((edge.from.clone(), edge.to.clone()), edge.clone());
            }
            let mut node_map: HashMap<String, PluginNode> =
                old.nodes.into_iter().map(|n| (n.path.clone(), n)).collect();
            for node in &new.nodes {
                node_map.insert(node.path.clone(), node.clone());
            }
            PluginSnapshot {
                schema_version: PLUGIN_STORE_SCHEMA_VERSION,
                nodes: node_map.into_values().collect(),
                edges: edge_map.into_values().collect(),
            }
        }
        None => new.clone(),
    };
    merged.nodes.sort_by(|a, b| a.path.cmp(&b.path));
    for node in &mut merged.nodes {
        node.annotations.sort_by(|a, b| a.key.cmp(&b.key));
    }
    merged
        .edges
        .sort_by(|a, b| (&a.from, &a.to).cmp(&(&b.from, &b.to)));
    merged
}

/// Resolve the path where a plugin's snapshot file is stored.
///
/// Uses the git common directory when available so the store is shared across
/// worktrees. Falls back to `<root>/.git/soll/plugins/<name>/data` when the
/// git common directory cannot be determined (e.g. outside a git repo or in
/// tests using a plain temporary directory).
fn snapshot_path(root: &Path, plugin_name: &str) -> PathBuf {
    let base = GitOdb::open(root)
        .map(|odb| odb.git_common_dir())
        .unwrap_or_else(|| root.join(".git"));

    base.join("soll")
        .join("plugins")
        .join(plugin_name)
        .join("data")
}

/// Serialize a [`PluginSnapshot`] to postcard bytes.
///
/// This is the pure serialization half of the persistence API, useful for
/// testing or for callers that manage their own I/O (e.g. writing into a
/// network buffer or an in-memory store).
///
/// # Errors
///
/// Returns an `io::Error` if postcard serialization fails.
pub fn serialize_snapshot(snapshot: &PluginSnapshot) -> io::Result<Vec<u8>> {
    postcard::to_allocvec(snapshot).map_err(io::Error::other)
}

/// Deserialize a [`PluginSnapshot`] from postcard bytes.
///
/// Returns `Ok(None)` when the stored schema version does not match
/// [`PLUGIN_STORE_SCHEMA_VERSION`], treating an outdated snapshot as a silent
/// cache miss rather than an error. This is the preferred eviction behavior:
/// callers get a clean slate without any special-casing.
///
/// Returns `Ok(Some(snapshot))` when deserialization succeeds and the schema
/// version matches. Returns `Err` on corrupt/unreadable bytes.
pub fn deserialize_snapshot(bytes: &[u8]) -> io::Result<Option<PluginSnapshot>> {
    let snapshot: PluginSnapshot = postcard::from_bytes(bytes).map_err(io::Error::other)?;
    if snapshot.schema_version != PLUGIN_STORE_SCHEMA_VERSION {
        return Ok(None);
    }
    Ok(Some(snapshot))
}

/// Write a plugin snapshot to disk.
///
/// Serializes `snapshot` with [`serialize_snapshot`] and writes the bytes to
/// `<git-common-dir>/soll/plugins/<plugin_name>/data`, creating all necessary
/// parent directories if they do not exist.
///
/// # Errors
///
/// Returns an `io::Error` on serialization, directory-creation, or write
/// failure.
pub fn write_snapshot(root: &Path, plugin_name: &str, snapshot: &PluginSnapshot) -> io::Result<()> {
    let path = snapshot_path(root, plugin_name);

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let bytes = serialize_snapshot(snapshot)?;

    let mut file = std::fs::File::create(&path)?;
    file.write_all(&bytes)
}

/// Read a plugin snapshot from disk.
///
/// Returns `Ok(None)` when no snapshot file exists for the given plugin (first
/// run or cache eviction), or when the stored schema version does not match
/// [`PLUGIN_STORE_SCHEMA_VERSION`] (silent cache eviction after a format
/// change). Returns `Ok(Some(snapshot))` on a successful, version-matched read.
/// Returns `Err` on corrupt data or any IO error other than file-not-found.
pub fn read_snapshot(root: &Path, plugin_name: &str) -> io::Result<Option<PluginSnapshot>> {
    match read_snapshot_bytes(root, plugin_name)? {
        Some(bytes) => deserialize_snapshot(&bytes),
        None => Ok(None),
    }
}

/// Read the raw bytes of a plugin snapshot file.
///
/// Returns `Ok(None)` when no snapshot file exists for the given plugin.
/// Callers that derive a cache key from the snapshot hash these bytes, so the
/// key covers exactly what [`read_snapshot`] decodes.
pub fn read_snapshot_bytes(root: &Path, plugin_name: &str) -> io::Result<Option<Vec<u8>>> {
    let path = snapshot_path(root, plugin_name);

    let mut file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}
