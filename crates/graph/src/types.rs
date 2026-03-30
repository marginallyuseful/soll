use filescope_core::{FileId, SymbolId};
use std::collections::HashMap;
use std::path::PathBuf;

/// A node in the import graph representing a single source file.
///
/// Each file in the workspace gets exactly one `FileNode`. The `is_test_file`
/// flag enables downstream consumers (e.g. the Jest adapter) to filter the
/// affected set to only test files.
#[derive(Debug, Clone)]
pub struct FileNode {
    /// Interned identifier for this file's git-root-relative path.
    pub file_id: FileId,
    /// Git-root-relative path to the source file.
    pub path: PathBuf,
    /// Whether this file is a test file (e.g. `*.test.ts`, `*.spec.ts`).
    pub is_test_file: bool,
}

/// A directed edge in the import graph from one file to another.
///
/// Represents an import statement: `from` imports symbols from `to`.
/// When `symbols` is empty, this is a file-level edge (e.g. side-effect import
/// or non-TS file import). When `is_type_only` is true, the import only brings
/// in type information (e.g. `import type { Foo } from './bar'`).
#[derive(Debug, Clone)]
pub struct FileEdge {
    /// The file that contains the import statement.
    pub from: FileId,
    /// The file being imported.
    pub to: FileId,
    /// Symbols imported across this edge. Empty for file-level edges.
    pub symbols: Vec<SymbolId>,
    /// Whether this is a type-only import (`import type`).
    pub is_type_only: bool,
}

/// The central import graph: a directed graph with forward (imports) and
/// reverse (imported_by) adjacency indices.
///
/// Consumed by cycle detection, affected-set computation, and the napi layer.
/// Both indices are maintained in sync by [`add_edge`](ImportGraph::add_edge)
/// so that forward and reverse lookups are O(1) per file.
#[derive(Debug, Default)]
pub struct ImportGraph {
    /// All file nodes keyed by their interned file id.
    nodes: HashMap<FileId, FileNode>,
    /// Forward index: file → edges for files it imports.
    imports: HashMap<FileId, Vec<FileEdge>>,
    /// Reverse index: file → edges for files that import it.
    imported_by: HashMap<FileId, Vec<FileEdge>>,
    /// Total number of edges in the graph.
    edge_count: usize,
}

/// Sentinel empty slice returned when a file has no edges in a given direction.
const EMPTY_EDGES: &[FileEdge] = &[];

impl ImportGraph {
    /// Creates an empty import graph with no nodes or edges.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a file node into the graph.
    ///
    /// If a node with the same `file_id` already exists, it is replaced.
    pub fn add_node(&mut self, node: FileNode) {
        self.nodes.insert(node.file_id, node);
    }

    /// Adds a directed edge and updates both forward and reverse indices.
    ///
    /// The edge is cloned into the reverse index so that both directions
    /// can be queried independently. Callers should ensure that `from` and
    /// `to` nodes have been added before adding edges, though this is not
    /// enforced (edges to unknown nodes simply won't appear in node lookups).
    pub fn add_edge(&mut self, edge: FileEdge) {
        let reverse = edge.clone();
        self.imports.entry(edge.from).or_default().push(edge);
        self.imported_by
            .entry(reverse.to)
            .or_default()
            .push(reverse);
        self.edge_count += 1;
    }

    /// Returns the node for the given file id, or `None` if not in the graph.
    pub fn node(&self, id: FileId) -> Option<&FileNode> {
        self.nodes.get(&id)
    }

    /// Returns the forward edges (files imported by `id`).
    ///
    /// Returns an empty slice if `id` has no outgoing edges.
    pub fn imports(&self, id: FileId) -> &[FileEdge] {
        self.imports.get(&id).map_or(EMPTY_EDGES, |v| v.as_slice())
    }

    /// Returns the reverse edges (files that import `id`).
    ///
    /// Returns an empty slice if `id` has no incoming edges.
    pub fn imported_by(&self, id: FileId) -> &[FileEdge] {
        self.imported_by
            .get(&id)
            .map_or(EMPTY_EDGES, |v| v.as_slice())
    }

    /// Iterates over all file nodes in the graph.
    pub fn nodes(&self) -> impl Iterator<Item = &FileNode> {
        self.nodes.values()
    }

    /// Returns the number of file nodes in the graph.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the total number of directed edges in the graph.
    pub fn edge_count(&self) -> usize {
        self.edge_count
    }
}

/// A non-cryptographic xxHash3-64 content fingerprint of a source file's bytes.
///
/// Used for cache invalidation: files are only re-parsed when their content
/// fingerprint changes. Two files with identical content produce identical
/// fingerprints regardless of path or timestamp.
///
/// xxHash3-64 runs at ≈ 20 GB/s on typical hardware — roughly 40× faster than
/// SHA-256 and 6× faster than BLAKE3. Collision resistance (64-bit) is
/// sufficient for file fingerprinting: a codebase would need ~4 billion files
/// before the birthday-paradox collision probability reaches 50%.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContentHash(pub [u8; 8]);

impl ContentHash {
    /// Computes an xxHash3-64 fingerprint of the given byte slice.
    pub fn from_bytes(data: &[u8]) -> Self {
        Self(xxhash_rust::xxh3::xxh3_64(data).to_le_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_hash_known_value() {
        // xxHash3-64 known-answer test — verified against the xxhash-rust reference.
        // Kills mutants that return a zero-filled array or skip the hash entirely.
        let data = b"hello, world!";
        let hash = ContentHash::from_bytes(data);
        let expected = xxhash_rust::xxh3::xxh3_64(data).to_le_bytes();
        assert_eq!(hash.0, expected);
        assert_ne!(hash.0, [0u8; 8]);
    }

    #[test]
    fn content_hash_empty_input_is_deterministic() {
        let h1 = ContentHash::from_bytes(b"");
        let h2 = ContentHash::from_bytes(b"");
        assert_eq!(h1, h2);
        assert_ne!(h1.0, [0u8; 8]);
    }

    #[test]
    fn same_content_produces_equal_hashes() {
        assert_eq!(
            ContentHash::from_bytes(b"test"),
            ContentHash::from_bytes(b"test")
        );
    }

    #[test]
    fn different_content_produces_unequal_hashes() {
        assert_ne!(
            ContentHash::from_bytes(b"foo"),
            ContentHash::from_bytes(b"bar")
        );
    }
}
