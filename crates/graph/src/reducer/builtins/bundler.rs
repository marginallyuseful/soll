//! GraphReducer that materializes bundler plugin data into the import graph.
//!
//! The Vite (and compatible) bundler plugin writes a [`PluginSnapshot`] to
//! `.git/soll/plugins/bundler/data` after each build. This reducer reads that
//! snapshot at the start of the next graph-build pass and adds:
//!
//! - A `FileNode` per [`PluginNode`] (annotated with `kind: "chunk"` and any
//!   other annotations the plugin stored).
//! - A `FileEdge` (Resolved, not type-only) per [`PluginEdge`] that connects a
//!   chunk node to one of the source files it contains.
//!
//! Existing chunk nodes (identified by the [`CHUNK_KIND_KEY`] annotation) are
//! cleared before the new snapshot is applied, so each run is a full replacement
//! rather than an accumulating merge.
//!
//! When no snapshot file exists (first run or after cache eviction), the reducer
//! is a no-op and the graph is left unchanged.
//!
//! # Pipeline position
//!
//! Registered as an always-on [`GraphReducer`] in [`compose_pipeline`] after
//! specifier reducers have resolved normal import edges. Chunk nodes and edges
//! supplement the regular graph; they do not replace it.
//!
//! [`compose_pipeline`]: crate::compose::compose_pipeline

use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::path::RootRelativePath;
use soll_core::{Annotation, FileId};
use soll_store::plugin_store::{read_snapshot, BUNDLER_SNAPSHOT};

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, FileNode};

/// Annotation key that marks a graph node as a bundler chunk.
///
/// The value is the string `"chunk"`. Consumers that need to distinguish chunk
/// nodes from regular source-file nodes (e.g. the `affected` output filter)
/// check for this annotation.
///
/// Uses `"type"` to match the JS plugin API convention where callers write
/// `annotations: { type: "chunk" }` when calling `addNode`.
pub const CHUNK_KIND_KEY: AnnotationKey<String> = AnnotationKey::new("type", TypeTag::String);

/// The annotation value stored under [`CHUNK_KIND_KEY`] for chunk nodes.
pub const CHUNK_KIND_VALUE: &str = "chunk";

/// Annotation key for the chunk's content hash (`[u8; 8]`).
///
/// Stored on chunk nodes to allow the affected-set BFS to detect when a
/// previously-emitted chunk has changed (e.g. after a rebuild with different
/// source files). The value is the first 8 bytes of the chunk file's hash as
/// produced by the bundler plugin.
pub const CHUNK_CONTENT_HASH_KEY: AnnotationKey<[u8; 8]> =
    AnnotationKey::new("content_hash", TypeTag::ContentHash8);

/// GraphReducer that reads the bundler plugin snapshot and adds chunk nodes +
/// chunk→source edges to the import graph.
///
/// Reads the snapshot from `<git-common-dir>/soll/plugins/bundler/data` (via
/// [`read_snapshot`]). When the snapshot is absent, the reducer is a no-op.
/// When it is present, all previous chunk nodes are removed and replaced with
/// the new snapshot contents.
#[derive(Debug)]
pub struct BundlerReducer;

impl BundlerReducer {
    /// Creates a new `BundlerReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for BundlerReducer {
    /// Returns a new `BundlerReducer`.
    fn default() -> Self {
        Self::new()
    }
}

impl GraphReducer for BundlerReducer {
    /// Returns the human-readable name of this reducer.
    fn name(&self) -> &str {
        "Bundler"
    }

    fn input_snapshots(&self) -> &'static [&'static str] {
        &[BUNDLER_SNAPSHOT]
    }

    /// Read the bundler plugin snapshot and apply it to the graph.
    ///
    /// Steps:
    /// 1. Read the snapshot from the plugin store using `ctx.root`.
    ///    If absent, return immediately (no-op).
    /// 2. Identify and remove all existing chunk nodes (those carrying
    ///    `CHUNK_KIND_KEY = "chunk"`) so old data is not left behind.
    /// 3. Add a `FileNode` for each `PluginNode`, restoring its annotations
    ///    via `Annotations::from_raw`.
    /// 4. Add a `FileEdge` for each `PluginEdge` whose target path is already
    ///    interned (i.e. the source file exists in the graph). Edges to unknown
    ///    paths are silently skipped.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        // Step 1: Read snapshot. A missing file is a valid first-run state.
        let snapshot = match read_snapshot(ctx.root, BUNDLER_SNAPSHOT) {
            Ok(Some(s)) => s,
            Ok(None) => return,
            Err(_) => return,
        };

        // Step 2: Remove all existing chunk nodes to ensure full replacement.
        #[allow(clippy::disallowed_methods)]
        let chunk_ids: Vec<FileId> = ctx
            .graph
            .nodes()
            .filter(|n| n.annotations.get(&CHUNK_KIND_KEY).as_deref() == Some(CHUNK_KIND_VALUE))
            .map(|n| n.file_id)
            .collect();

        for id in chunk_ids {
            ctx.graph.remove_node(id);
        }

        // Step 3: Add new chunk nodes from the snapshot.
        for plugin_node in &snapshot.nodes {
            let chunk_fid = FileId::new(ctx.interner.intern(&plugin_node.path));

            // Restore annotations from the raw cached entries stored by the plugin.
            let raw: Vec<Annotation> = plugin_node
                .annotations
                .iter()
                .map(|ca| Annotation {
                    key: ca.key.clone(),
                    value: ca.value.clone(),
                })
                .collect();
            let annotations = Annotations::from_raw(raw);

            ctx.graph.add_node(FileNode {
                file_id: chunk_fid,
                path: RootRelativePath::new(&plugin_node.path),
                annotations,
            });
        }

        // Step 4: Add chunk→source edges.
        // Only edges whose target path is already interned (meaning the source
        // file node exists in the graph) are created. Targets outside the
        // workspace — e.g. node_modules or files the plugin listed but soll
        // did not discover — are silently skipped.
        let mut edges_to_add: Vec<FileEdge> = Vec::new();
        for plugin_edge in &snapshot.edges {
            let from_fid = FileId::new(ctx.interner.intern(&plugin_edge.from));

            // Only emit the edge when the target is already known to the interner
            // (i.e. it was discovered as a source file before this reducer ran).
            if let Some(to_sym) = ctx.interner.lookup(&plugin_edge.to) {
                let to_fid = FileId::new(to_sym);
                edges_to_add.push(FileEdge {
                    from: from_fid,
                    to: to_fid,
                    kind: EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                    raw_specifier: None,
                });
            }
        }

        for edge in edges_to_add {
            ctx.graph.add_edge(edge);
        }
    }
}
