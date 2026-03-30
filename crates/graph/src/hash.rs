//! Content fingerprinting for cache invalidation.
//!
//! Provides per-file and subgraph fingerprinting so that unchanged files can
//! be skipped during incremental rebuilds. Uses xxHash3-64 via [`ContentHash`].

use std::collections::HashMap;
use std::path::Path;

use filescope_core::vfs::Vfs;
use filescope_core::FileId;

use crate::types::{ContentHash, ImportGraph};

impl ContentHash {
    /// Computes an xxHash3-64 fingerprint of the file at `path` via the provided [`Vfs`].
    ///
    /// Reads the file via the provided [`Vfs`] trait object, enabling
    /// in-memory testing without touching the real disk.
    pub fn from_file(path: &Path, vfs: &dyn Vfs) -> std::io::Result<Self> {
        let data = vfs.read(path)?;
        Ok(Self::from_bytes(&data))
    }

    /// Returns the fingerprint as a lowercase hexadecimal string (16 chars).
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{:02x}", b)).collect()
    }
}

/// Computes content fingerprints for all files in the graph.
///
/// Reads each file via the provided [`Vfs`] trait object and computes its
/// xxHash3-64 fingerprint. Files that cannot be read (e.g. deleted since the
/// graph was built) are silently skipped.
pub fn hash_graph_files(graph: &ImportGraph, vfs: &dyn Vfs) -> HashMap<FileId, ContentHash> {
    let mut hashes = HashMap::new();
    for node in graph.nodes() {
        if let Ok(hash) = ContentHash::from_file(&node.path, vfs) {
            hashes.insert(node.file_id, hash);
        }
    }
    hashes
}
