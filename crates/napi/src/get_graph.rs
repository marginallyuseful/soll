//! Walker that converts the live `ImportGraph` into a sorted vector of
//! per-file `JsFileEntry` payloads for the `getGraph` napi method.
//!
//! Pure — given the build result, the walker is a serialisation pass.

use std::collections::HashMap;

use soll_graph::facts_pipeline::GraphBuildResult;
use soll_graph::types::{EdgeKind, FileEdge, FileNode};

use soll_core::SymbolFlow;

use crate::conversions::{
    JsExportRecord, JsExternalImport, JsFileEntry, JsImportEdge, JsSymbolFlow,
};

/// Builds the per-file payloads from a finished `GraphBuildResult`.
///
/// Sorted ascending by file path. Includes every node in the graph.
pub fn build_entries(result: &GraphBuildResult) -> Vec<JsFileEntry> {
    let interner = &result.interner;
    let graph = &result.graph;

    // Invert the package→files index into a files→packages index so each
    // node's external-import list is a single map lookup.
    let mut external_by_file: HashMap<soll_core::FileId, Vec<String>> = HashMap::new();
    for (pkg, file_ids) in graph.external_imported_by_iter() {
        for &fid in file_ids {
            external_by_file
                .entry(fid)
                .or_default()
                .push(pkg.to_owned());
        }
    }

    let mut entries: Vec<JsFileEntry> = graph
        .nodes()
        .map(|node| build_one(node, graph, interner, &external_by_file))
        .collect();

    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

fn build_one(
    node: &FileNode,
    graph: &soll_graph::types::ImportGraph,
    interner: &soll_core::interner::Interner,
    external_by_file: &HashMap<soll_core::FileId, Vec<String>>,
) -> JsFileEntry {
    let mut imports: Vec<JsImportEdge> = graph
        .imports(node.file_id)
        .map(|edge| edge_to_js(edge, graph, interner))
        .collect();

    imports.sort_by(|a, b| {
        a.to.cmp(&b.to).then_with(|| {
            a.raw_specifier
                .as_deref()
                .unwrap_or("")
                .cmp(b.raw_specifier.as_deref().unwrap_or(""))
        })
    });

    let mut external_imports: Vec<JsExternalImport> = external_by_file
        .get(&node.file_id)
        .map(|pkgs| {
            pkgs.iter()
                .map(|p| JsExternalImport {
                    package: p.clone(),
                    raw_specifier: None,
                })
                .collect()
        })
        .unwrap_or_default();
    external_imports.sort_by(|a, b| a.package.cmp(&b.package));

    JsFileEntry {
        path: node.path.as_str().to_owned(),
        annotations: HashMap::new(),
        exports: Vec::<JsExportRecord>::new(),
        imports,
        external_imports,
    }
}

fn edge_to_js(
    edge: &FileEdge,
    graph: &soll_graph::types::ImportGraph,
    interner: &soll_core::interner::Interner,
) -> JsImportEdge {
    let to = graph
        .node(edge.to)
        .map(|n| n.path.as_str().to_owned())
        .unwrap_or_default();

    let raw_specifier = edge
        .raw_specifier
        .as_ref()
        .map(|spec| interner.resolve(spec.0).to_owned());

    // Pipeline currently emits only Resolved / Unresolved / Dynamic for
    // file→file edges. The "typeOnly" distinction is preserved separately
    // on `edge.is_type_only`; lift it into the JS-facing kind so callers
    // don't have to inspect both fields.
    let kind = if edge.is_type_only {
        "typeOnly"
    } else {
        edge_kind_str(edge.kind)
    };

    JsImportEdge {
        to,
        raw_specifier,
        kind: kind.to_owned(),
        is_type_only: edge.is_type_only,
        symbols: edge
            .symbol_flow
            .as_ref()
            .map(|f| symbol_flow_to_js(f, interner)),
    }
}

fn symbol_flow_to_js(flow: &SymbolFlow, interner: &soll_core::interner::Interner) -> JsSymbolFlow {
    if flow.is_wildcard {
        JsSymbolFlow {
            kind: "wildcard".to_string(),
            names: None,
        }
    } else if flow.names.is_empty() {
        JsSymbolFlow {
            kind: "fileLevel".to_string(),
            names: None,
        }
    } else {
        let names = flow
            .names
            .iter()
            .map(|sid| interner.resolve(sid.0).to_owned())
            .collect();
        JsSymbolFlow {
            kind: "named".to_string(),
            names: Some(names),
        }
    }
}

fn edge_kind_str(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Resolved => "resolved",
        EdgeKind::Unresolved => "unresolved",
        EdgeKind::TypeOnly => "typeOnly",
        EdgeKind::Dynamic => "dynamic",
        EdgeKind::SideEffect => "sideEffect",
    }
}

