use std::collections::HashSet;

use soll_core::FileId;
use soll_lockfile::manifest::ImporterChange;

use crate::types::ImportGraph;

/// Returns the files that an importer change selects.
///
/// A lockfile importer is a workspace package, and its changed dependency
/// names can only affect the files of that package. For each change this
/// returns the files under the importer directory that import one of the
/// changed names. A change with `all_files` selects every file under the
/// importer directory. The caller adds them to the changed files. Importers
/// outside the graph give no files. An empty directory is the repository root.
pub fn importer_seed_files(graph: &ImportGraph, changes: &[ImporterChange]) -> Vec<FileId> {
    let mut seeds = Vec::new();
    let mut seen = HashSet::new();
    for change in changes {
        let prefix = if change.dir.is_empty() {
            String::new()
        } else {
            format!("{}/", change.dir)
        };
        let under_importer = |file_id: FileId| {
            graph
                .node(file_id)
                .is_some_and(|node| node.path.as_str().starts_with(&prefix))
        };
        if change.all_files {
            for node in graph.nodes_by_path() {
                if node.path.as_str().starts_with(&prefix) && seen.insert(node.file_id) {
                    seeds.push(node.file_id);
                }
            }
        }
        for name in &change.names {
            for &file_id in graph.files_importing_external(name) {
                if under_importer(file_id) && seen.insert(file_id) {
                    seeds.push(file_id);
                }
            }
        }
    }
    seeds
}

/// Returns the changed files followed by the files that importer changes
/// select, which is the seed list of an affected-set computation.
pub fn seed_ids_with_importers(
    graph: &ImportGraph,
    changed_ids: &[FileId],
    changes: &[ImporterChange],
) -> Vec<FileId> {
    changed_ids
        .iter()
        .copied()
        .chain(importer_seed_files(graph, changes))
        .collect()
}
