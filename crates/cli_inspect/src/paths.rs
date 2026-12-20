//! Compact output for the `soll inspect --format paths` mode.

use std::path::Path;

use soll_graph::facts_pipeline::GraphBuildResult;

use crate::output::StructuralFilter;
use crate::traverse::traverse_with_depth;

/// The files around the inspected file, one list for each direction.
///
/// Each list is sorted by path and names a file once. A file in a cycle with
/// the root appears in both lists. The root itself is not listed.
#[derive(Debug, PartialEq, Eq)]
pub struct PathLists {
    /// Paths of the files that the inspected file depends on.
    pub imports: Vec<String>,
    /// Paths of the files that depend on the inspected file.
    pub importers: Vec<String>,
}

/// Number of paths that [`PathLists::cap`] removed from each list.
#[derive(Debug, PartialEq, Eq)]
pub struct OmittedCounts {
    /// Number of `imports` paths that the cap removed.
    pub imports: usize,
    /// Number of `importers` paths that the cap removed.
    pub importers: usize,
}

impl PathLists {
    /// Keeps the first `max` paths of each list and counts the removed paths.
    ///
    /// The lists stay sorted.
    pub fn cap(&mut self, max: usize) -> OmittedCounts {
        let omitted = OmittedCounts {
            imports: self.imports.len().saturating_sub(max),
            importers: self.importers.len().saturating_sub(max),
        };
        self.imports.truncate(max);
        self.importers.truncate(max);
        omitted
    }
}

/// Lists the files around `file_path`, sorted by path in each direction.
///
/// `max_depth` limits the traversal as in [`traverse_with_depth`]. Returns
/// `None` when `file_path` is not in the graph.
pub fn inspect_paths(
    file_path: &str,
    root: &Path,
    result: &GraphBuildResult,
    structural_filter: &StructuralFilter,
    max_depth: Option<usize>,
) -> Option<PathLists> {
    let traversal = traverse_with_depth(file_path, root, result, structural_filter, max_depth)?;
    let mut imports = traversal.imports;
    let mut importers = traversal.importers;
    imports.sort_unstable();
    importers.sort_unstable();
    Some(PathLists { imports, importers })
}
