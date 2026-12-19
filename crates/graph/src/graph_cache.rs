//! Conversion between in-memory ImportGraph and the serializable GraphCacheFile.
//!
//! The graph cache stores a complete pre-reducer ImportGraph on disk so that
//! runs with no changes can skip facts collection and specifier resolution.
//! All FileId values are converted to string indices for serialization since
//! InternId values are not stable across runs.

use soll_core::annotations::{Annotation, Annotations};
use soll_core::ids::SymbolId;
use soll_core::interner::{InternId, Interner};
use soll_core::path::RootRelativePath;
use soll_core::symbol_flow::SymbolFlow;
use soll_core::{Diagnostic, DiagnosticBag, ErrorCode, FileId, LineColumn, Span};
use soll_store::types::{
    CachedAnnotation, CachedDiagnostic, CachedExternalNode, CachedGraphEdge, CachedGraphNode,
    GraphCacheFile,
};
use std::collections::HashMap;

use crate::types::{EdgeKind, ExternalNode, FileEdge, FileNode, ImportGraph};

/// Converts an `ImportGraph` and its `Interner` into a `GraphCacheFile`.
///
/// All `FileId` values are resolved to strings and stored in a flat `strings`
/// table. Edges and nodes reference positions in that table via `u32` indices
/// so the cache is self-contained and does not require a live interner to load.
///
/// This function is the serialization half of the graph cache round-trip;
/// [`graph_from_cached`] is the deserialization half.
pub fn graph_to_cached(graph: &ImportGraph, interner: &Interner) -> GraphCacheFile {
    // ── Build the string table ─────────────────────────────────────────────
    // Collect all unique FileId values referenced anywhere in the graph.
    let mut string_table: Vec<String> = Vec::new();
    let mut id_to_idx: HashMap<FileId, u32> = HashMap::new();

    let add_file_id =
        |file_id: FileId, string_table: &mut Vec<String>, id_to_idx: &mut HashMap<FileId, u32>| {
            id_to_idx.entry(file_id).or_insert_with(|| {
                let idx = string_table.len() as u32;
                string_table.push(file_id.resolve(interner).to_owned());
                idx
            });
        };

    // Nodes contribute their own FileId.
    for node in graph.nodes() {
        add_file_id(node.file_id, &mut string_table, &mut id_to_idx);
    }
    // Edges contribute from + to FileIds.
    for edge in graph.edge_arena() {
        add_file_id(edge.from, &mut string_table, &mut id_to_idx);
        add_file_id(edge.to, &mut string_table, &mut id_to_idx);
    }
    // Forward index keys contribute their FileId (may already be present).
    for (file_id, _) in graph.forward_index() {
        add_file_id(*file_id, &mut string_table, &mut id_to_idx);
    }
    // Reverse index keys contribute their FileId (may already be present).
    for (file_id, _) in graph.reverse_index() {
        add_file_id(*file_id, &mut string_table, &mut id_to_idx);
    }
    // External imported-by values contribute their FileId (may already be present).
    for (_, file_ids) in graph.external_imported_by_iter() {
        for &file_id in file_ids {
            add_file_id(file_id, &mut string_table, &mut id_to_idx);
        }
    }

    // ── Convert nodes ─────────────────────────────────────────────────────
    let nodes: Vec<CachedGraphNode> = graph
        .nodes()
        .map(|node| {
            let file_id_idx = id_to_idx[&node.file_id];
            let annotations = node
                .annotations
                .raw_entries()
                .iter()
                .map(|a| CachedAnnotation {
                    key: a.key.clone(),
                    value: a.value.clone(),
                })
                .collect();
            CachedGraphNode {
                file_id_idx,
                path: node.path.as_str().to_owned(),
                annotations,
            }
        })
        .collect();

    // ── Convert edges ─────────────────────────────────────────────────────
    let edges: Vec<CachedGraphEdge> = graph
        .edge_arena()
        .iter()
        .map(|edge| {
            let from_idx = id_to_idx[&edge.from];
            let to_idx = id_to_idx[&edge.to];
            let kind = edge_kind_to_str(edge.kind).to_owned();
            let (symbols, is_wildcard) = match &edge.symbol_flow {
                Some(sf) => {
                    let syms = sf
                        .names
                        .iter()
                        .map(|sid| interner.resolve(sid.0).to_owned())
                        .collect();
                    (syms, sf.is_wildcard)
                }
                None => (Vec::new(), false),
            };
            let raw_specifier = edge
                .raw_specifier
                .map(|ms| interner.resolve(ms.0).to_owned());
            CachedGraphEdge {
                from_idx,
                to_idx,
                kind,
                is_type_only: edge.is_type_only,
                symbols,
                is_wildcard,
                raw_specifier,
            }
        })
        .collect();

    // ── Convert forward adjacency ─────────────────────────────────────────
    let forward: Vec<(u32, Vec<u32>)> = graph
        .forward_index()
        .map(|(file_id, edge_indices)| (id_to_idx[file_id], edge_indices.to_vec()))
        .collect();

    // ── Convert reverse adjacency ─────────────────────────────────────────
    let reverse: Vec<(u32, Vec<u32>)> = graph
        .reverse_index()
        .map(|(file_id, edge_indices)| (id_to_idx[file_id], edge_indices.to_vec()))
        .collect();

    // ── Convert external nodes + external_imported_by ─────────────────────
    let external_nodes: Vec<CachedExternalNode> = graph
        .external_nodes_iter()
        .map(|(name, _node)| CachedExternalNode {
            name: name.to_owned(),
            imported_by: graph
                .files_importing_external(name)
                .iter()
                .map(|fid| id_to_idx[fid])
                .collect(),
        })
        .collect();

    let external_imported_by: Vec<(String, Vec<u32>)> = graph
        .external_imported_by_iter()
        .map(|(name, file_ids)| {
            let indices = file_ids.iter().map(|fid| id_to_idx[fid]).collect();
            (name.to_owned(), indices)
        })
        .collect();

    GraphCacheFile {
        invalidation_key: [0u8; 8],
        strings: string_table,
        nodes,
        edges,
        forward,
        reverse,
        external_nodes,
        external_imported_by,
        diagnostics: Vec::new(),
    }
}

pub fn diagnostics_to_cached(diagnostics: &DiagnosticBag) -> Vec<CachedDiagnostic> {
    diagnostics
        .diagnostics()
        .iter()
        .map(|diagnostic| CachedDiagnostic {
            code_name: diagnostic.code.name().to_owned(),
            message: diagnostic.message.clone(),
            file: diagnostic.file.clone(),
            span_start_end: diagnostic.span.map(|span| (span.start, span.end)),
            line_column: diagnostic
                .location
                .map(|location| (location.line, location.column)),
            help: diagnostic.help.clone(),
        })
        .collect()
}

pub fn diagnostics_from_cached(cached: &[CachedDiagnostic]) -> Option<DiagnosticBag> {
    let mut diagnostics = DiagnosticBag::new();
    for entry in cached {
        let mut diagnostic = Diagnostic::new(
            ErrorCode::from_name(&entry.code_name)?,
            entry.message.clone(),
        );
        diagnostic.file = entry.file.clone();
        diagnostic.span = entry.span_start_end.map(|(start, end)| Span { start, end });
        diagnostic.location = entry
            .line_column
            .map(|(line, column)| LineColumn { line, column });
        diagnostic.help = entry.help.clone();
        diagnostics.push(diagnostic);
    }
    Some(diagnostics)
}

/// Restores an `ImportGraph` and a fresh `Interner` from a `GraphCacheFile`.
///
/// A new interner is constructed by interning every string in `cached.strings`
/// in order, producing an `InternId` for each. The returned `InternId` values
/// are not guaranteed to match those from the original build run; all graph
/// identifiers are reconstructed consistently from the new interner.
///
/// This function is the deserialization half of the graph cache round-trip;
/// [`graph_to_cached`] is the serialization half.
pub fn graph_from_cached(cached: &GraphCacheFile) -> (ImportGraph, Interner) {
    let mut interner = Interner::new();

    // Intern every string in order so that position == InternId value within
    // the new interner. Build a Vec<InternId> for O(1) index→id lookups.
    let id_map: Vec<InternId> = cached.strings.iter().map(|s| interner.intern(s)).collect();

    // ── Reconstruct nodes ─────────────────────────────────────────────────
    let nodes: HashMap<FileId, FileNode> = cached
        .nodes
        .iter()
        .map(|cn| {
            let intern_id = id_map[cn.file_id_idx as usize];
            let file_id = FileId::new(intern_id);
            let path = RootRelativePath::new(cn.path.clone());
            let annotations = Annotations::from_raw(
                cn.annotations
                    .iter()
                    .map(|ca| Annotation {
                        key: ca.key.clone(),
                        value: ca.value.clone(),
                    })
                    .collect(),
            );
            let node = FileNode {
                file_id,
                path,
                annotations,
            };
            (file_id, node)
        })
        .collect();

    // ── Reconstruct edges ─────────────────────────────────────────────────
    let edges: Vec<FileEdge> = cached
        .edges
        .iter()
        .map(|ce| {
            let from = FileId::new(id_map[ce.from_idx as usize]);
            let to = FileId::new(id_map[ce.to_idx as usize]);
            let kind = str_to_edge_kind(&ce.kind);
            let symbol_flow = if ce.symbols.is_empty() && !ce.is_wildcard {
                None
            } else {
                let names: Vec<SymbolId> = ce
                    .symbols
                    .iter()
                    .map(|s| SymbolId::new(interner.intern(s)))
                    .collect();
                Some(SymbolFlow {
                    names,
                    is_wildcard: ce.is_wildcard,
                })
            };
            let raw_specifier = ce
                .raw_specifier
                .as_ref()
                .map(|s| soll_core::ModuleSpecifier::new(interner.intern(s)));
            FileEdge {
                from,
                to,
                kind,
                is_type_only: ce.is_type_only,
                symbol_flow,
                raw_specifier,
            }
        })
        .collect();

    // ── Reconstruct forward adjacency ─────────────────────────────────────
    let imports: HashMap<FileId, Vec<u32>> = cached
        .forward
        .iter()
        .map(|(str_idx, edge_indices)| {
            let file_id = FileId::new(id_map[*str_idx as usize]);
            (file_id, edge_indices.clone())
        })
        .collect();

    // ── Reconstruct reverse adjacency ─────────────────────────────────────
    let imported_by: HashMap<FileId, Vec<u32>> = cached
        .reverse
        .iter()
        .map(|(str_idx, edge_indices)| {
            let file_id = FileId::new(id_map[*str_idx as usize]);
            (file_id, edge_indices.clone())
        })
        .collect();

    // ── Reconstruct external nodes ────────────────────────────────────────
    let external_nodes: HashMap<String, ExternalNode> = cached
        .external_nodes
        .iter()
        .map(|cen| {
            let node = ExternalNode {
                name: cen.name.clone(),
            };
            (cen.name.clone(), node)
        })
        .collect();

    // ── Reconstruct external_imported_by ──────────────────────────────────
    let external_imported_by: HashMap<String, Vec<FileId>> = cached
        .external_imported_by
        .iter()
        .map(|(name, indices)| {
            let file_ids: Vec<FileId> = indices
                .iter()
                .map(|&idx| FileId::new(id_map[idx as usize]))
                .collect();
            (name.clone(), file_ids)
        })
        .collect();

    let graph = ImportGraph::from_parts(
        nodes,
        edges,
        imports,
        imported_by,
        external_nodes,
        external_imported_by,
    );

    (graph, interner)
}

/// Maps an `EdgeKind` variant to its canonical string representation.
///
/// Used when serializing edges into the cache. The string form is stable across
/// code changes that may reorder or extend the enum.
fn edge_kind_to_str(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Resolved => "Resolved",
        EdgeKind::Unresolved => "Unresolved",
        EdgeKind::TypeOnly => "TypeOnly",
        EdgeKind::InlineTypeOnly => "InlineTypeOnly",
        EdgeKind::Dynamic => "Dynamic",
        EdgeKind::SideEffect => "SideEffect",
    }
}

/// Parses an `EdgeKind` from its canonical string representation.
///
/// Unrecognized strings fall back to `EdgeKind::Resolved` so that forward-
/// compatible cache reads do not hard-fail when a new variant is added.
fn str_to_edge_kind(s: &str) -> EdgeKind {
    match s {
        "Resolved" => EdgeKind::Resolved,
        "Unresolved" => EdgeKind::Unresolved,
        "TypeOnly" => EdgeKind::TypeOnly,
        "InlineTypeOnly" => EdgeKind::InlineTypeOnly,
        "Dynamic" => EdgeKind::Dynamic,
        "SideEffect" => EdgeKind::SideEffect,
        _ => EdgeKind::Resolved,
    }
}
