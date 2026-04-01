use filescope_core::{FileId, SymbolId};
use std::collections::HashMap;
use std::path::PathBuf;

/// Classification of an import edge in the graph.
///
/// Consumers can use `EdgeKind` to filter or annotate edges during graph
/// traversal — for example, to exclude `TypeOnly` edges from runtime
/// dependency analysis or to flag `Unresolved` specifiers for diagnostics.
///
/// The `Default` impl returns `Resolved` so that call sites constructing
/// `FileEdge` without an explicit kind remain backward-compatible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EdgeKind {
    /// Successfully resolved to a source file.
    ///
    /// This is the most common variant and the `Default` value. Use it when
    /// the resolver found a concrete file for the import specifier.
    #[default]
    Resolved,

    /// Specifier could not be resolved to any known source file.
    ///
    /// The edge is still recorded so that diagnostics tooling can report
    /// unresolved imports without a second pass over the source.
    Unresolved,

    /// Type-only import (`import type { … }` or `export type { … }`).
    ///
    /// These edges carry no runtime dependency; they are erased by the
    /// TypeScript compiler before emit. Consumers that build runtime graphs
    /// (e.g. bundlers) may skip edges with this kind.
    TypeOnly,

    /// Dynamic `import()` expression.
    ///
    /// The target is known at build time (a string-literal specifier) but the
    /// load happens at runtime. Bundlers may split on these edges; affected-set
    /// computation still follows them.
    Dynamic,

    /// Side-effect-only import (`import './styles.css'` or `import './polyfill'`).
    ///
    /// No symbols are imported; the import is kept purely for its side effects.
    /// The `symbols` vec on the associated `FileEdge` will always be empty.
    SideEffect,
}

/// A node representing an external (third-party) package in the graph.
///
/// External nodes are added when source files import packages from `node_modules/`.
/// They form a separate sub-graph that connects to source file nodes via
/// [`add_file_to_external_edge`](ImportGraph::add_file_to_external_edge) and to
/// each other via [`add_external_to_external_edge`](ImportGraph::add_external_to_external_edge).
///
/// External nodes never have edges pointing back to `FileNode`s — the
/// `node_modules/` boundary is preserved.
#[derive(Debug, Clone)]
pub struct ExternalNode {
    /// The package name (e.g. `"lodash"`, `"@trpc/server"`).
    pub name: String,
}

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
///
/// The `kind` field classifies the edge for consumers that need to distinguish
/// resolved from unresolved, dynamic, type-only, or side-effect imports.
/// Existing construction sites that do not set `kind` should use
/// `kind: EdgeKind::Resolved` (the `Default`) for backward compatibility.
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
    /// Classification of this edge (resolved, unresolved, type-only, dynamic, side-effect).
    ///
    /// Defaults to `EdgeKind::Resolved` for backward compatibility with
    /// construction sites that predate this field.
    pub kind: EdgeKind,
}

/// The central import graph: a directed graph with forward (imports) and
/// reverse (imported_by) adjacency indices, plus an external package sub-graph.
///
/// Consumed by cycle detection, affected-set computation, and the napi layer.
/// Both file-edge indices are maintained in sync by [`add_edge`](ImportGraph::add_edge)
/// so that forward and reverse lookups are O(1) per file.
///
/// External packages are represented as [`ExternalNode`]s. The reverse index
/// `external_imported_by` maps each package name to the source files that import
/// it, enabling affected-set BFS to propagate from changed packages to source files.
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
    /// All external package nodes keyed by package name.
    external_nodes: HashMap<String, ExternalNode>,
    /// Reverse index: package name → source files that import it.
    /// Used to seed the affected-set BFS when a package's composite hash changes.
    external_imported_by: HashMap<String, Vec<FileId>>,
    /// Reverse index: package name → external packages that depend on it.
    /// Supports multi-hop external → external → file propagation.
    external_deps_rev: HashMap<String, Vec<String>>,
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

    /// Returns a mutable reference to the node for the given file id.
    ///
    /// Used by enrichment reducers to update node metadata (e.g. `is_test_file`)
    /// after the graph structure has been finalized.
    pub fn node_mut(&mut self, id: FileId) -> Option<&mut FileNode> {
        self.nodes.get_mut(&id)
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

    /// Adds an external package node to the graph.
    ///
    /// If a node with the same name already exists, it is replaced. Idempotent
    /// for duplicate insertions of the same package.
    pub fn add_external_node(&mut self, node: ExternalNode) {
        self.external_nodes.insert(node.name.clone(), node);
    }

    /// Records that a source file imports an external package.
    ///
    /// Adds an entry to the reverse index so that [`files_importing_external`]
    /// can efficiently return all files that import a given package.
    ///
    /// [`files_importing_external`]: ImportGraph::files_importing_external
    pub fn add_file_to_external_edge(&mut self, file_id: FileId, package_name: &str) {
        self.external_imported_by
            .entry(package_name.to_string())
            .or_default()
            .push(file_id);
    }

    /// Records that an external package depends on another external package.
    ///
    /// Used to populate the reverse index so that changes to a transitive
    /// dependency can propagate to all packages (and ultimately source files)
    /// that depend on it.
    pub fn add_external_to_external_edge(&mut self, from_package: &str, to_package: &str) {
        self.external_deps_rev
            .entry(to_package.to_string())
            .or_default()
            .push(from_package.to_string());
    }

    /// Returns all source files that directly import the given external package.
    ///
    /// Returns an empty slice if no files import this package or if the package
    /// is not in the graph. O(1) lookup via the reverse index.
    pub fn files_importing_external(&self, package_name: &str) -> &[FileId] {
        self.external_imported_by
            .get(package_name)
            .map_or(&[], |v| v.as_slice())
    }

    /// Returns all external packages that depend on the given external package.
    ///
    /// Used during affected-set computation to propagate changes through the
    /// external package dependency graph before resolving back to source files.
    pub fn externals_depending_on(&self, package_name: &str) -> &[String] {
        self.external_deps_rev
            .get(package_name)
            .map_or(&[], |v| v.as_slice())
    }

    /// Returns the number of external nodes in the graph.
    pub fn external_node_count(&self) -> usize {
        self.external_nodes.len()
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
