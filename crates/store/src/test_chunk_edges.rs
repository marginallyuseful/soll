//! Test→chunk edge store: concurrent-safe append-only persistence.
//!
//! Each edge records a test→chunk relationship with dual content hash keying.
//! The store is a length-prefixed postcard file. Multiple processes can append
//! concurrently (`O_APPEND` atomicity for writes < `PIPE_BUF`). Loading
//! deduplicates (last-write-wins per `(test_path, chunk_path)` key). Compaction
//! rewrites the file with only the latest entries and prunes deleted tests.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::path::Path;

/// A single test→chunk edge with content hashes for cache validity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestChunkEdge {
    /// Composite key: `${testPath}::${project}`.
    pub test_path: String,
    /// Git-root-relative chunk path.
    pub chunk_path: String,
    /// Content hash of the test file at recording time.
    pub test_content_hash: [u8; 8],
    /// Content hash of the chunk file at recording time.
    pub chunk_content_hash: [u8; 8],
    /// Resolved source files for conservative fallback on stale edges.
    pub source_files: Vec<String>,
    /// Origin-stripped URLs recorded during the test.
    pub recorded_urls: Vec<String>,
}

/// Operations on the test→chunk edge store file.
pub struct EdgeStore;

impl EdgeStore {
    /// Appends a single edge to the store file. Concurrent-safe via `O_APPEND`.
    pub fn append(store_path: &Path, edge: &TestChunkEdge) -> std::io::Result<()> {
        let bytes = postcard::to_allocvec(edge)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let len = (bytes.len() as u32).to_le_bytes();

        if let Some(parent) = store_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(store_path)?;
        // Single write call for atomicity (len prefix + payload < PIPE_BUF).
        let mut record = Vec::with_capacity(4 + bytes.len());
        record.extend_from_slice(&len);
        record.extend_from_slice(&bytes);
        file.write_all(&record)
    }

    /// Loads all edges, deduplicated (last-write-wins per key pair).
    pub fn load(store_path: &Path) -> std::io::Result<Vec<TestChunkEdge>> {
        if !store_path.exists() {
            return Ok(Vec::new());
        }
        let file = File::open(store_path)?;
        let mut reader = BufReader::new(file);
        let mut edges: HashMap<(String, String), TestChunkEdge> = HashMap::new();

        loop {
            let mut len_buf = [0u8; 4];
            match reader.read_exact(&mut len_buf) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e),
            }
            let len = u32::from_le_bytes(len_buf) as usize;
            let mut payload = vec![0u8; len];
            reader.read_exact(&mut payload)?;
            if let Ok(edge) = postcard::from_bytes::<TestChunkEdge>(&payload) {
                let key = (edge.test_path.clone(), edge.chunk_path.clone());
                edges.insert(key, edge);
            }
            // Silently skip corrupt records.
        }

        Ok(edges.into_values().collect())
    }

    /// Compacts the store: deduplicates and prunes edges for deleted tests.
    pub fn compact(store_path: &Path, current_test_keys: &[String]) -> std::io::Result<()> {
        let edges = Self::load(store_path)?;
        let current: std::collections::HashSet<&str> =
            current_test_keys.iter().map(|s| s.as_str()).collect();

        // Rewrite the file with only current, deduplicated edges.
        let file = File::create(store_path)?;
        let mut writer = std::io::BufWriter::new(file);

        for edge in edges {
            if current.contains(edge.test_path.as_str()) {
                let bytes = postcard::to_allocvec(&edge)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
                let len = (bytes.len() as u32).to_le_bytes();
                writer.write_all(&len)?;
                writer.write_all(&bytes)?;
            }
        }
        writer.flush()
    }
}
