//! Graph reducer that links an unresolved workspace import to its package.

use std::collections::BTreeMap;

use rustc_hash::FxHashMap;
use soll_core::path::RootRelativePath;
use soll_core::FileId;

use super::resolve_utils::{bare_package_name, is_relative_specifier};
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, FileNode};

/// Links an import that names a workspace package but resolves to no file to a
/// node for the manifest of that package (`<package dir>/package.json`).
///
/// The manifest node links to every file of the package. A change to any
/// package file then selects every importer that TypeScript could not resolve,
/// even though no edge reaches the changed file. The node can appear in
/// `affected` output as a non-source file. It exists in the graph only when
/// some import of the package is unresolved.
#[derive(Debug, Default)]
pub struct PackageNodeReducer;

impl PackageNodeReducer {
    /// Creates the reducer.
    pub fn new() -> Self {
        Self
    }
}

fn manifest_path(package_dir: &str) -> String {
    if package_dir.is_empty() {
        "package.json".to_owned()
    } else {
        format!("{package_dir}/package.json")
    }
}

impl GraphReducer for PackageNodeReducer {
    fn name(&self) -> &str {
        "PackageNode"
    }

    /// Adds one Unresolved edge from each importer to the manifest node, and
    /// one Resolved edge from the manifest node to each file of the package.
    /// The files of a package come from a sorted path index built once.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let importers: Vec<(FileId, String, bool)> = ctx
            .graph
            .edge_arena()
            .iter()
            .filter(|edge| edge.kind == EdgeKind::Unresolved)
            .filter_map(|edge| {
                let specifier = match edge.raw_specifier {
                    Some(raw) => ctx.interner.get(raw.0)?,
                    None if ctx.graph.node(edge.to).is_none() => ctx.interner.get(edge.to.0)?,
                    None => return None,
                };
                if is_relative_specifier(specifier) {
                    return None;
                }
                let package = ctx.topology.find_by_name(bare_package_name(specifier))?;
                let dir = RootRelativePath::from_absolute(&package.path, ctx.root)?;
                Some((edge.from, dir.as_str().to_owned(), edge.is_type_only))
            })
            .collect();
        if importers.is_empty() {
            return;
        }

        #[allow(clippy::disallowed_methods)]
        let files_by_path: BTreeMap<String, FileId> = ctx
            .graph
            .nodes()
            .map(|node| (node.path.as_str().to_owned(), node.file_id))
            .collect();
        let mut manifest_nodes: FxHashMap<String, FileId> = FxHashMap::default();

        for (from, package_dir, is_type_only) in importers {
            let manifest = manifest_path(&package_dir);
            let node_id = match manifest_nodes.get(&manifest) {
                Some(&id) => id,
                None => {
                    let id = FileId::new(ctx.interner.intern(&manifest));
                    if ctx.graph.node(id).is_none() {
                        ctx.graph.add_node(FileNode {
                            file_id: id,
                            path: RootRelativePath::new(manifest.clone()),
                            annotations: Default::default(),
                        });
                    }
                    for to in package_files(&files_by_path, &package_dir) {
                        if to != id {
                            ctx.graph.add_edge(FileEdge {
                                from: id,
                                to,
                                is_type_only: false,
                                kind: EdgeKind::Resolved,
                                symbol_flow: None,
                                raw_specifier: None,
                            });
                        }
                    }
                    manifest_nodes.insert(manifest, id);
                    id
                }
            };
            if node_id != from {
                ctx.graph.add_edge(FileEdge {
                    from,
                    to: node_id,
                    is_type_only,
                    kind: EdgeKind::Unresolved,
                    symbol_flow: None,
                    raw_specifier: None,
                });
            }
        }
    }
}

fn package_files(files_by_path: &BTreeMap<String, FileId>, package_dir: &str) -> Vec<FileId> {
    if package_dir.is_empty() {
        return files_by_path.values().copied().collect();
    }
    let prefix = format!("{package_dir}/");
    files_by_path
        .range(prefix.clone()..)
        .take_while(|(path, _)| path.starts_with(&prefix))
        .map(|(_, &id)| id)
        .collect()
}
