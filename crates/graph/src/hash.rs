//! Content hashing for cache invalidation.
//!
//! Provides per-file and subgraph hashing so that unchanged files can be
//! skipped during incremental rebuilds. Uses SHA-256 via [`ContentHash`].

use std::collections::HashMap;
use std::path::Path;

use filescope_core::FileId;

use crate::types::{ContentHash, ImportGraph};

impl ContentHash {
    /// Computes a SHA-256 hash of the file at `path`.
    ///
    /// Returns an `io::Error` if the file cannot be read.
    pub fn from_file(path: &Path) -> std::io::Result<Self> {
        let data = std::fs::read(path)?;
        Ok(Self::from_bytes(&data))
    }

    /// Returns the hash as a lowercase hexadecimal string (64 chars).
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{:02x}", b)).collect()
    }
}

/// Computes content hashes for all files in the graph.
///
/// Reads each file from disk and computes its SHA-256 hash. Files that
/// cannot be read (e.g. deleted since the graph was built) are silently
/// skipped.
pub fn hash_graph_files(graph: &ImportGraph) -> HashMap<FileId, ContentHash> {
    let mut hashes = HashMap::new();
    for node in graph.nodes() {
        if let Ok(hash) = ContentHash::from_file(&node.path) {
            hashes.insert(node.file_id, hash);
        }
    }
    hashes
}
