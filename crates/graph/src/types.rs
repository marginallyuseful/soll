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

/// A SHA-256 content hash of a source file's bytes.
///
/// Used for cache invalidation: files are only re-parsed when their content
/// hash changes. Two files with identical content produce identical hashes
/// regardless of path or timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContentHash(pub [u8; 32]);

impl ContentHash {
    /// Computes a SHA-256 hash of the given byte slice.
    pub fn from_bytes(data: &[u8]) -> Self {
        let mut hash = [0u8; 32];
        sha256(data, &mut hash);
        Self(hash)
    }
}

/// Minimal SHA-256 implementation (FIPS 180-4).
///
/// Avoids pulling in an external crate for a single use case. Will be
/// replaced by `sha2` or `ring` when the store crate adds crypto dependencies.
fn sha256(data: &[u8], out: &mut [u8; 32]) {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    // Pre-processing: padding
    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    // Process each 512-bit (64-byte) block
    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    for (i, val) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&val.to_be_bytes());
    }
}
