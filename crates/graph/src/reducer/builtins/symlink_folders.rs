use std::path::Path;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use soll_core::path::RootRelativePath;
use soll_core::{FileId, ModuleSpecifier};
use soll_parser::types::{ExportKind, ParsedFile};
use soll_resolver::extension_probing::{probe_extensions_with_index, probe_extensions_with_set};
use soll_resolver::ts_replay::ReplayOutcome;
use soll_resolver::typescript::strip_vite_query;

use super::resolve_utils::{is_relative_specifier, resolve_relative_base};
use super::ts_replay::SharedReplay;
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, ImportGraph};

#[derive(Debug, Default)]
pub struct SymlinkFolderEdgeReducer {
    replay: Arc<SharedReplay>,
}

impl SymlinkFolderEdgeReducer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sharing(replay: Arc<SharedReplay>) -> Self {
        Self { replay }
    }

    fn target(
        &self,
        ctx: &ReducerContext<'_>,
        from: &Path,
        real_folder: &str,
        name: &str,
    ) -> Option<String> {
        let probe = format!("{real_folder}/{name}");
        let replayed = self.replay.get(ctx).and_then(|replay| {
            let specifier = relative_specifier(from, &probe);
            match replay.resolve(from, &specifier) {
                ReplayOutcome::File(path) => RootRelativePath::from_absolute(&path, replay.root())
                    .map(|p| p.as_str().to_owned()),
                _ => None,
            }
        });
        let exact = || {
            ctx.file_set
                .is_some_and(|set| set.contains(&probe))
                .then(|| probe.clone())
        };
        replayed
            .or_else(exact)
            .or_else(|| match (ctx.extension_index, ctx.file_set) {
                (Some(index), _) => probe_extensions_with_index(&probe, index).map(str::to_owned),
                (None, Some(set)) => probe_extensions_with_set(&probe, set),
                (None, None) => None,
            })
    }
}

fn references(parsed: &ParsedFile) -> impl Iterator<Item = (ModuleSpecifier, bool, bool)> + '_ {
    let imports = parsed
        .imports
        .iter()
        .map(|import| (import.specifier, import.is_type_only, import.is_dynamic));
    let re_exports = parsed
        .exports
        .iter()
        .filter_map(|export| match &export.kind {
            ExportKind::ReExportNamed { source }
            | ExportKind::ReExportWildcard { source }
            | ExportKind::ReExportNamespace { source, .. } => {
                Some((*source, export.is_type_only, false))
            }
            ExportKind::Named | ExportKind::Default => None,
        });
    imports.chain(re_exports)
}

fn has_edge(graph: &ImportGraph, from: FileId, to: FileId, is_type_only: bool) -> bool {
    graph
        .imports(from)
        .any(|edge| edge.to == to && (is_type_only || !edge.is_type_only))
}

fn relative_specifier(from: &Path, target: &str) -> String {
    let directory: Vec<&str> = from
        .parent()
        .and_then(Path::to_str)
        .unwrap_or("")
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let target: Vec<&str> = target.split('/').collect();
    let common = directory
        .iter()
        .zip(&target)
        .take_while(|(a, b)| a == b)
        .count();
    let mut specifier = "../".repeat(directory.len() - common);
    if specifier.is_empty() {
        specifier.push_str("./");
    }
    specifier.push_str(&target[common..].join("/"));
    specifier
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
            for (specifier, is_type_only, is_dynamic) in references(&fact.parsed) {
                let specifier = strip_vite_query(specifier.resolve(ctx.interner));
                if !is_relative_specifier(specifier) {
                    continue;
                }
                let from = Path::new(fact.path.as_str());
                let Some(base) = resolve_relative_base(specifier, from) else {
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
                let Some(found) = self.target(ctx, from, real_folder, name) else {
                    continue;
                };
                let to = FileId::from_root_relative(&RootRelativePath::new(found), ctx.interner);
                if to == fact.file_id || ctx.graph.node(to).is_none() {
                    continue;
                }
                edges.push(FileEdge {
                    from: fact.file_id,
                    to,
                    kind: if is_dynamic {
                        EdgeKind::Dynamic
                    } else {
                        EdgeKind::Resolved
                    },
                    is_type_only,
                    symbol_flow: None,
                    raw_specifier: None,
                });
            }
        }
        for edge in edges {
            if !has_edge(ctx.graph, edge.from, edge.to, edge.is_type_only) {
                ctx.graph.add_edge(edge);
            }
        }
    }
}

fn real_folder_of(root: &Path, real_root: &Path, folder: &str) -> Option<String> {
    let mut path = root.to_path_buf();
    let linked = folder.split('/').any(|part| {
        path.push(part);
        std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink())
    });
    if !linked {
        return None;
    }
    let real = std::fs::canonicalize(root.join(folder)).ok()?;
    let relative = RootRelativePath::from_absolute(&real, real_root)?;
    (relative.as_str() != folder).then(|| relative.as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_specifier_climbs_to_the_common_folder() {
        assert_eq!(
            relative_specifier(Path::new("test/k.test.ts"), "src/real/a"),
            "../src/real/a"
        );
        assert_eq!(
            relative_specifier(Path::new("src/x/k.ts"), "src/real/a"),
            "../real/a"
        );
        assert_eq!(
            relative_specifier(Path::new("k.ts"), "src/real/a"),
            "./src/real/a"
        );
        assert_eq!(relative_specifier(Path::new("src/k.ts"), "src/a"), "./a");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_without_a_link_has_no_real_folder() {
        let root = tempfile::TempDir::new().expect("a directory");
        std::fs::create_dir_all(root.path().join("src/real")).expect("directories");
        std::os::unix::fs::symlink("real", root.path().join("src/linkdir")).expect("a link");
        let real_root = std::fs::canonicalize(root.path()).expect("a root");
        assert_eq!(real_folder_of(root.path(), &real_root, "src/real"), None);
        assert_eq!(real_folder_of(root.path(), &real_root, "src/Real"), None);
        assert_eq!(
            real_folder_of(root.path(), &real_root, "src/linkdir"),
            Some("src/real".to_string())
        );
    }
}
