//! Merges a chunk overlay into the import graph.
//!
//! Chunk overlay entries become `FileNode`s annotated with `kind: "chunk"` and
//! `content_hash: [u8; 8]`. Edges are added from each chunk node to its source
//! files. Existing chunk nodes are cleared before merge (full replacement).

use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_core::Interner;
use soll_store::chunk_overlay::ChunkOverlay;

use crate::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

/// Annotation key marking a node as a chunk (value: `"chunk"`).
pub const CHUNK_KIND_KEY: AnnotationKey<String> = AnnotationKey::new("kind", TypeTag::String);
/// Annotation value for chunk nodes.
pub const CHUNK_KIND_VALUE: &str = "chunk";
/// Annotation key for the chunk's content hash (`[u8; 8]`).
pub const CHUNK_CONTENT_HASH_KEY: AnnotationKey<[u8; 8]> =
    AnnotationKey::new("content_hash", TypeTag::ContentHash8);

/// Clears all existing chunk nodes and their edges from the graph,
/// then adds chunk nodes and edges from the overlay.
pub fn merge_chunk_overlay(
    graph: &mut ImportGraph,
    interner: &mut Interner,
    overlay: &ChunkOverlay,
) {
    // Phase 1: Identify and remove existing chunk nodes.
    let chunk_ids: Vec<FileId> = graph
        .nodes()
        .filter(|n| n.annotations.get(&CHUNK_KIND_KEY).as_deref() == Some(CHUNK_KIND_VALUE))
        .map(|n| n.file_id)
        .collect();

    for id in &chunk_ids {
        graph.remove_node(*id);
    }

    // Phase 2: Add new chunk nodes + edges.
    for entry in &overlay.chunks {
        let chunk_fid = FileId::new(interner.intern(&entry.chunk_path));

        let mut annotations = Annotations::new();
        annotations.set(&CHUNK_KIND_KEY, &CHUNK_KIND_VALUE.to_owned());
        annotations.set(&CHUNK_CONTENT_HASH_KEY, &entry.content_hash);

        graph.add_node(FileNode {
            file_id: chunk_fid,
            path: RootRelativePath::new(&entry.chunk_path),
            annotations,
        });

        // Add edges from chunk → each source file.
        for source_path in &entry.source_files {
            if let Some(source_sym) = interner.lookup(source_path) {
                let source_fid = FileId::new(source_sym);
                graph.add_edge(FileEdge {
                    from: chunk_fid,
                    to: source_fid,
                    kind: EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                });
            }
            // Source files not in the graph are silently skipped — they may be
            // node_modules paths or files outside the workspace.
        }
    }
}
