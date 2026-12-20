//! Compact output for the `soll inspect --format paths` mode.

use std::path::Path;

use soll_graph::facts_pipeline::GraphBuildResult;

use crate::output::StructuralFilter;
use crate::traverse::traverse_with_depth;

/// Lists the files around `file_path` as one record per line.
///
/// Each line is `import <path>` for a file that `file_path` depends on, or
/// `importer <path>` for a file that depends on it. Import lines come first.
/// Each group is sorted by path and names a file once. A file in a cycle with
/// the root appears in both groups. The root itself is not listed.
///
/// `max_depth` limits the traversal as in [`traverse_with_depth`]. Returns
/// `None` when `file_path` is not in the graph.
pub fn inspect_paths(
    file_path: &str,
    root: &Path,
    result: &GraphBuildResult,
    structural_filter: &StructuralFilter,
    max_depth: Option<usize>,
) -> Option<Vec<String>> {
    let traversal = traverse_with_depth(file_path, root, result, structural_filter, max_depth)?;
    let mut imports = traversal.imports;
    let mut importers = traversal.importers;
    imports.sort_unstable();
    importers.sort_unstable();
    Some(
        imports
            .into_iter()
            .map(|p| format!("import {p}"))
            .chain(importers.into_iter().map(|p| format!("importer {p}")))
            .collect(),
    )
}
