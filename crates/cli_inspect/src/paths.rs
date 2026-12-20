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

/// Lines of the paths format after the `--max` cap, with the cut counts.
#[derive(Debug, PartialEq, Eq)]
pub struct CappedPaths {
    /// The lines that stay, in the original order.
    pub lines: Vec<String>,
    /// Number of `import` lines that the cap removed.
    pub omitted_imports: usize,
    /// Number of `importer` lines that the cap removed.
    pub omitted_importers: usize,
}

/// Keeps at most `max` `import` lines and at most `max` `importer` lines.
///
/// `lines` come from [`inspect_paths`]. The cap keeps the first lines of
/// each direction, so the result stays sorted.
pub fn cap_paths(lines: Vec<String>, max: usize) -> CappedPaths {
    let mut capped = CappedPaths {
        lines: Vec::new(),
        omitted_imports: 0,
        omitted_importers: 0,
    };
    let mut imports = 0;
    let mut importers = 0;
    for line in lines {
        let (kept, omitted) = if line.starts_with("import ") {
            (&mut imports, &mut capped.omitted_imports)
        } else {
            (&mut importers, &mut capped.omitted_importers)
        };
        if *kept < max {
            *kept += 1;
            capped.lines.push(line);
        } else {
            *omitted += 1;
        }
    }
    capped
}
