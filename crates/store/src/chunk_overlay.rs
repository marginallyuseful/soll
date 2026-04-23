//! Chunk overlay: serialized chunk-to-source mappings written by bundler plugins.
//!
//! The overlay is a postcard-serialized file containing all build output chunks
//! and their source files. Bundler plugins write this after each build. The graph
//! merger reads it and adds chunk nodes + edges to the import graph.

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

/// A single build output chunk and the source files compiled into it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChunkEntry {
    /// Git-root-relative path to the output chunk (e.g., `dist/assets/checkout-a1b2.js`).
    pub chunk_path: String,
    /// 8-byte content hash of the chunk file (xxHash64).
    pub content_hash: [u8; 8],
    /// Git-root-relative paths to all source files in this chunk.
    pub source_files: Vec<String>,
}

/// The full chunk overlay written by a bundler plugin after each build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChunkOverlay {
    /// Schema version for forward compatibility.
    pub schema_version: u32,
    /// All chunks in the build output.
    pub chunks: Vec<ChunkEntry>,
}

/// Writes a chunk overlay to the given writer as postcard bytes.
pub fn write_overlay(writer: &mut dyn Write, overlay: &ChunkOverlay) -> std::io::Result<()> {
    let bytes = postcard::to_allocvec(overlay)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    writer.write_all(&bytes)
}

/// Reads a chunk overlay from the given reader.
pub fn read_overlay(reader: &mut dyn Read) -> std::io::Result<ChunkOverlay> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    postcard::from_bytes(&bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
}
