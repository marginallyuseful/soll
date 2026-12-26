use std::path::Path;

use rustc_hash::FxHashMap;
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_resolver::extension_probing::{probe_extensions_with_index, probe_extensions_with_set};
use soll_resolver::typescript::strip_vite_query;

use super::resolve_utils::{is_relative_specifier, resolve_relative_base};
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

#[derive(Debug, Default)]
pub struct SymlinkFolderEdgeReducer;

impl SymlinkFolderEdgeReducer {
    pub fn new() -> Self {
        Self
    }
}

impl GraphReducer for SymlinkFolderEdgeReducer {
    fn name(&self) -> &str {
        "SymlinkFolderEdges"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        if ctx.extension_index.is_none() && ctx.file_set.is_none() {
            return;
        }
        let mut real_root = None;
        let mut folders: FxHashMap<String, Option<String>> = FxHashMap::default();
        let mut edges = Vec::new();
        for (_, fact) in ctx.facts.iter() {
            for import in &fact.parsed.imports {
                let specifier = import.specifier.resolve(ctx.interner);
                let specifier = strip_vite_query(specifier);
                if !is_relative_specifier(specifier) {
                    continue;
                }
                let Some(base) = resolve_relative_base(specifier, Path::new(fact.path.as_str()))
                else {
                    continue;
                };
                let Some((folder, name)) = base.rsplit_once('/') else {
                    continue;
                };
                let real_folder = folders.entry(folder.to_owned()).or_insert_with(|| {
                    let root = real_root.get_or_insert_with(|| {
                        std::fs::canonicalize(ctx.root).unwrap_or_else(|_| ctx.root.to_path_buf())
                    });
                    real_folder_of(ctx.root, root, folder)
                });
                let Some(real_folder) = real_folder else {
                    continue;
                };
                let probe = format!("{real_folder}/{name}");
                let found = match (ctx.extension_index, ctx.file_set) {
                    (Some(index), _) => {
                        probe_extensions_with_index(&probe, index).map(str::to_owned)
                    }
                    (None, Some(set)) => probe_extensions_with_set(&probe, set),
                    (None, None) => None,
                };
                let Some(found) = found else {
                    continue;
                };
                let to = FileId::from_root_relative(&RootRelativePath::new(found), ctx.interner);
                if to == fact.file_id
                    || ctx.graph.node(to).is_none()
                    || ctx.graph.imports(fact.file_id).any(|edge| edge.to == to)
                {
                    continue;
                }
                edges.push(FileEdge {
                    from: fact.file_id,
                    to,
                    kind: if import.is_dynamic {
                        EdgeKind::Dynamic
                    } else {
                        EdgeKind::Resolved
                    },
                    is_type_only: import.is_type_only,
                    symbol_flow: None,
                    raw_specifier: None,
                });
            }
        }
        for edge in edges {
            if !ctx
                .graph
                .imports(edge.from)
                .any(|existing| existing.to == edge.to)
            {
                ctx.graph.add_edge(edge);
            }
        }
    }
}

fn real_folder_of(root: &Path, real_root: &Path, folder: &str) -> Option<String> {
    let real = std::fs::canonicalize(root.join(folder)).ok()?;
    let relative = RootRelativePath::from_absolute(&real, real_root)?;
    (relative.as_str() != folder).then(|| relative.as_str().to_owned())
}
