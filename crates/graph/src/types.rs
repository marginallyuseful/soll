use serde::{Deserialize, Serialize};
use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::symbol_flow::SymbolFlow;
use soll_core::{FileId, ModuleSpecifier};
use std::collections::HashMap;

/// Classification of an import edge in the graph.
///
/// Consumers can use `EdgeKind` to filter or annotate edges during graph
/// traversal — for example, to exclude `TypeOnly` edges from runtime
/// dependency analysis or to flag `Unresolved` specifiers for diagnostics.
///
/// The `Default` impl returns `Resolved` so that call sites constructing
/// `FileEdge` without an explicit kind remain backward-compatible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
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

    /// Side-effect import (`import './styles.css'` or `import './polyfill'`), or an
    /// inline type import that the compiler keeps (`import { type A } from './a'`
    /// under `verbatimModuleSyntax`, `preserveValueImports` or
    /// `importsNotUsedAsValues`).
    ///
    /// A plain side-effect import has no symbols. A kept inline type import keeps
    /// its symbol flow: the default task prunes through it, and the test task
    /// reads every export of the target.
    SideEffect,

    /// Edge from a pytest test file to a test file that declares `pytest_plugins`.
    ///
    /// pytest imports the declared plugin modules when it collects the declaring file, so the
    /// edge selects each test file of the run when the declaring file changes. It has no raw
    /// specifier. Taint that runs only after collection does not cross it. Every other consumer
    /// treats it like `SideEffect`.
    PluginDeclaration,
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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalNode {
    /// The package name (e.g. `"lodash"`, `"@trpc/server"`).
    pub name: String,
}

/// A node in the import graph representing a single source file.
///
/// Each file in the workspace gets exactly one `FileNode`. Metadata such as
/// barrel classification is stored in the `annotations` bag rather than as
/// dedicated fields, allowing collectors and reducers to attach arbitrary
/// typed data without modifying this struct.
///
/// `path` is stored as a `RootRelativePath` — a forward-slash-separated string
/// relative to the workspace root. This guarantees that the graph never contains
/// absolute paths, matching the tech-strategy.md invariant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileNode {
    /// Interned identifier for this file's git-root-relative path.
    pub file_id: FileId,
    /// Git-root-relative path to the source file.
    ///
    /// Stored as a [`RootRelativePath`] rather than a [`std::path::PathBuf`] so
    /// that consumers receive portable, forward-slash-separated paths directly
    /// without stripping the workspace root prefix at every call site.
    pub path: RootRelativePath,
    /// Typed key-value metadata bag for node-level annotations.
    ///
    /// Barrel classification is stored under the `"barrel"` key as a
    /// [`BarrelInfo`](soll_core::annotations::Annotations) value.
    /// Other enrichment reducers can add their own keys without changing
    /// this struct.
    pub annotations: Annotations,
}

/// A directed edge in the import graph from one file to another.
///
/// Represents an import statement: `from` imports symbols from `to`.
/// Symbol-level information is stored directly as an `Option<SymbolFlow>` field.
/// `None` means the edge carries no named imports (file-level or side-effect import).
///
/// The `kind` field classifies the edge for consumers that need to distinguish
/// resolved from unresolved, dynamic, type-only, or side-effect imports.
/// Existing construction sites that do not set `kind` should use
/// `kind: EdgeKind::Resolved` (the `Default`) for backward compatibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEdge {
    /// The file that contains the import statement.
    pub from: FileId,
    /// The file being imported.
    pub to: FileId,
    /// Classification of this edge (resolved, unresolved, type-only, dynamic, side-effect).
    ///
    /// Defaults to `EdgeKind::Resolved` for backward compatibility with
    /// construction sites that predate this field.
    pub kind: EdgeKind,
    /// Whether this is a type-only import (`import type`).
    pub is_type_only: bool,
    /// Symbol-level import information. `None` means file-level import (no named symbols).
    ///
    /// Names are in the export name space of `to`: an import edge lists the imported
    /// names, not the local aliases. A re-export edge lists the names that `from`
    /// exposes, and an aliased re-export (`export { a as b }`) also lists the source name.
    ///
    /// This replaces the generic `Annotations` bag previously used to store `SymbolFlow`
    /// under `SYMBOL_FLOW_KEY`. By storing `SymbolFlow` directly, we avoid three allocations
    /// per edge: the `Vec` for the annotations list, the `String` key, and the postcard
    /// serialization buffer.
    pub symbol_flow: Option<SymbolFlow>,
    /// The raw import specifier as written in source, interned via the graph's interner.
    ///
    /// `None` means the edge was not produced by an import statement (synthetic config or
    /// structural edge — e.g. test-file → vitest config, css-chunk → vite config,
    /// tsconfig `extends`, plugin-authored edges). Storing the interned id avoids
    /// allocating per edge; resolution to `&str` happens only at JSON-render time.
    pub raw_specifier: Option<ModuleSpecifier>,
}

/// The central import graph: a directed graph with forward (imports) and
/// reverse (imported_by) adjacency indices, plus an external package sub-graph.
///
/// Consumed by cycle detection, affected-set computation, and the napi layer.
/// Both file-edge indices are maintained in sync by [`add_edge`](ImportGraph::add_edge)
/// so that forward and reverse lookups are O(1) per file.
///
/// Edges are stored once in a `Vec<FileEdge>` arena. Both forward and reverse
/// adjacency lists hold `u32` indices into the arena instead of full edge copies,
/// eliminating the deep clone previously required by `add_edge`. For a graph with
/// N edges this reduces allocations from 2N edge copies to N edge inserts + 2N
/// four-byte integer pushes.
///
/// External packages are represented as [`ExternalNode`]s. The reverse index
/// `external_imported_by` maps each package name to the source files that import
/// it, enabling affected-set BFS to propagate from changed packages to source files.
#[derive(Debug, Default)]
pub struct ImportGraph {
    /// All file nodes keyed by their interned file id.
    nodes: HashMap<FileId, FileNode>,
    /// All edges stored once in insertion order (the arena).
    edges: Vec<FileEdge>,
    /// Forward index: file → edge indices for files it imports.
    imports: HashMap<FileId, Vec<u32>>,
    /// Reverse index: file → edge indices for files that import it.
    imported_by: HashMap<FileId, Vec<u32>>,
    /// All external package nodes keyed by package name.
    external_nodes: HashMap<String, ExternalNode>,
    /// Reverse index: package name → source files that import it.
    /// Used to seed the affected-set BFS when a package's composite hash changes.
    external_imported_by: HashMap<String, Vec<FileId>>,
    /// Reverse index: package name → external packages that depend on it.
    /// Supports multi-hop external → external → file propagation.
    external_deps_rev: HashMap<String, Vec<String>>,
}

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
    /// The edge is stored once in the arena (`edges` vec). Both the forward
    /// (`imports`) and reverse (`imported_by`) adjacency lists record only a
    /// `u32` index into the arena, eliminating the deep clone previously needed
    /// to maintain two independent copies of each edge.
    ///
    /// Callers should ensure that `from` and `to` nodes have been added before
    /// adding edges, though this is not enforced (edges to unknown nodes simply
    /// won't appear in node lookups).
    pub fn add_edge(&mut self, edge: FileEdge) {
        let idx = self.edges.len() as u32;
        self.imports.entry(edge.from).or_default().push(idx);
        self.imported_by.entry(edge.to).or_default().push(idx);
        self.edges.push(edge);
    }

    /// Returns the node for the given file id, or `None` if not in the graph.
    pub fn node(&self, id: FileId) -> Option<&FileNode> {
        self.nodes.get(&id)
    }

    /// Returns a mutable reference to the node for the given file id.
    ///
    /// Used by enrichment reducers to update node metadata (e.g. `is_barrel`)
    /// after the graph structure has been finalized.
    pub fn node_mut(&mut self, id: FileId) -> Option<&mut FileNode> {
        self.nodes.get_mut(&id)
    }

    /// Returns an iterator over the forward edges (files imported by `id`).
    ///
    /// Resolves `u32` arena indices to `&FileEdge` references on the fly.
    /// Returns an empty iterator if `id` has no outgoing edges.
    pub fn imports(&self, id: FileId) -> impl Iterator<Item = &FileEdge> + '_ {
        self.imports
            .get(&id)
            .map(|indices| indices.as_slice())
            .unwrap_or(&[])
            .iter()
            .map(|&idx| &self.edges[idx as usize])
    }

    /// Returns an iterator over the reverse edges (files that import `id`).
    ///
    /// Resolves `u32` arena indices to `&FileEdge` references on the fly.
    /// Returns an empty iterator if `id` has no incoming edges.
    pub fn imported_by(&self, id: FileId) -> impl Iterator<Item = &FileEdge> + '_ {
        self.imported_by
            .get(&id)
            .map(|indices| indices.as_slice())
            .unwrap_or(&[])
            .iter()
            .map(|&idx| &self.edges[idx as usize])
    }

    /// Returns the number of forward edges (imports) for `id`.
    ///
    /// Equivalent to `graph.imports(id).count()` but O(1) — reads the index
    /// list length directly without traversing the arena.
    pub fn import_count(&self, id: FileId) -> usize {
        self.imports.get(&id).map_or(0, |v| v.len())
    }

    /// Returns the number of reverse edges (imported_by) for `id`.
    ///
    /// Equivalent to `graph.imported_by(id).count()` but O(1) — reads the
    /// index list length directly without traversing the arena.
    pub fn imported_by_count(&self, id: FileId) -> usize {
        self.imported_by.get(&id).map_or(0, |v| v.len())
    }

    /// Returns `true` if `id` has no outgoing import edges.
    ///
    /// Equivalent to `graph.imports(id).next().is_none()` but O(1).
    pub fn has_no_imports(&self, id: FileId) -> bool {
        self.imports.get(&id).is_none_or(|v| v.is_empty())
    }

    /// Removes a file node and all associated edges from the graph.
    ///
    /// Removes the node entry, its forward and reverse adjacency lists, and
    /// cleans references to this node from other nodes' adjacency lists.
    /// Edge arena entries are not reclaimed (they become unreachable).
    pub fn remove_node(&mut self, id: FileId) {
        self.nodes.remove(&id);
        self.imports.remove(&id);
        self.imported_by.remove(&id);
        // Clean references from other nodes' forward lists (edges targeting this node).
        for indices in self.imports.values_mut() {
            indices.retain(|&idx| self.edges[idx as usize].to != id);
        }
        // Clean references from other nodes' reverse lists (edges originating from this node).
        for indices in self.imported_by.values_mut() {
            indices.retain(|&idx| self.edges[idx as usize].from != id);
        }
    }

    /// Iterates over all file nodes in the graph in an unspecified order.
    ///
    /// Clippy rejects calls to this method. Use [`nodes_by_path`](Self::nodes_by_path),
    /// or allow the call where the order cannot reach output.
    pub fn nodes(&self) -> impl Iterator<Item = &FileNode> {
        self.nodes.values()
    }

    /// Iterates over all file nodes in the graph in path order.
    ///
    /// Use this instead of [`nodes`](Self::nodes) when the visit order decides
    /// the order of edges or other data that the graph cache stores.
    pub fn nodes_by_path(&self) -> impl Iterator<Item = &FileNode> {
        let mut nodes: Vec<&FileNode> = self.nodes.values().collect();
        nodes.sort_unstable_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
        nodes.into_iter()
    }

    /// Returns the number of file nodes in the graph.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the total number of active directed edges in the graph.
    ///
    /// Counts by summing the forward adjacency list lengths, which accurately
    /// reflects edges even after `remove_edge` soft-deletes — removed edges have
    /// their indices purged from the forward lists. O(nodes) but `edge_count`
    /// is called infrequently (once per graph build at reporting time).
    pub fn edge_count(&self) -> usize {
        self.imports.values().map(|v| v.len()).sum()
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

    /// Removes all edges between `from` and `to` from both adjacency index lists.
    ///
    /// Returns the number of edges removed. If no matching edge exists, returns 0.
    /// Both the forward (`imports`) and reverse (`imported_by`) index lists are updated.
    ///
    /// Note: removed edges are soft-deleted — their arena slots are retained so
    /// that existing `u32` indices held by other parts of the index remain valid.
    /// The arena is short-lived (one graph build), so compaction is unnecessary.
    pub fn remove_edge(&mut self, from: FileId, to: FileId) -> usize {
        let mut removed = 0;

        if let Some(indices) = self.imports.get_mut(&from) {
            let before = indices.len();
            indices.retain(|&idx| self.edges[idx as usize].to != to);
            removed = before - indices.len();
        }

        if let Some(indices) = self.imported_by.get_mut(&to) {
            indices.retain(|&idx| self.edges[idx as usize].from != from);
        }

        removed
    }

    /// Returns the number of external nodes in the graph.
    pub fn external_node_count(&self) -> usize {
        self.external_nodes.len()
    }

    /// Returns a reference to the edge arena.
    ///
    /// Exposes the raw `Vec<FileEdge>` so that serialization and cache layers can
    /// iterate edges without going through the adjacency index.
    pub fn edge_arena(&self) -> &[FileEdge] {
        &self.edges
    }

    /// Returns an iterator over `(file_id, edge_indices)` for the forward adjacency index.
    ///
    /// Used by the graph cache to snapshot the forward index without re-computing it
    /// from the edge arena. Each yielded pair maps a file to the `u32` indices of its
    /// outgoing edges in the arena.
    pub fn forward_index(&self) -> impl Iterator<Item = (&FileId, &[u32])> + '_ {
        self.imports.iter().map(|(id, v)| (id, v.as_slice()))
    }

    /// Returns an iterator over `(file_id, edge_indices)` for the reverse adjacency index.
    ///
    /// Used by the graph cache to snapshot the reverse index without re-computing it
    /// from the edge arena. Each yielded pair maps a file to the `u32` indices of edges
    /// that point into it.
    pub fn reverse_index(&self) -> impl Iterator<Item = (&FileId, &[u32])> + '_ {
        self.imported_by.iter().map(|(id, v)| (id, v.as_slice()))
    }

    /// Returns an iterator over `(package_name, &ExternalNode)` for all external nodes.
    ///
    /// Used by the graph cache to serialize external package metadata without exposing
    /// the internal `HashMap` directly.
    pub fn external_nodes_iter(&self) -> impl Iterator<Item = (&str, &ExternalNode)> + '_ {
        self.external_nodes.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Returns an iterator over `(package_name, file_id_slice)` for the external
    /// imported-by reverse index.
    ///
    /// Used by the graph cache to serialize the reverse index mapping each external
    /// package to the source files that import it.
    pub fn external_imported_by_iter(&self) -> impl Iterator<Item = (&str, &[FileId])> + '_ {
        self.external_imported_by
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_slice()))
    }

    /// Reconstructs an `ImportGraph` from its constituent parts.
    ///
    /// Used by the graph cache deserialization to rebuild the graph without
    /// replaying the full pipeline. The caller must ensure that the adjacency
    /// indices (`imports`, `imported_by`) are consistent with the edge arena so
    /// that `u32` index lookups remain valid.
    pub fn from_parts(
        nodes: HashMap<FileId, FileNode>,
        edges: Vec<FileEdge>,
        imports: HashMap<FileId, Vec<u32>>,
        imported_by: HashMap<FileId, Vec<u32>>,
        external_nodes: HashMap<String, ExternalNode>,
        external_imported_by: HashMap<String, Vec<FileId>>,
    ) -> Self {
        Self {
            nodes,
            edges,
            imports,
            imported_by,
            external_nodes,
            external_imported_by,
            external_deps_rev: HashMap::new(),
        }
    }
}

// ContentHash has been moved to soll_facts::types::ContentHash.
// It is re-exported from this crate's lib.rs for backward compatibility.
