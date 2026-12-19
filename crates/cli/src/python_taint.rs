//! Taint of the Python files that soll cannot analyse.

use soll_core::FileId;
use soll_facts::custom::non_literal::NON_LITERAL_IMPORTS;
use soll_facts::python::PYTHON_OVERSIZED;
use soll_graph::affected::AffectedSet;
use soll_graph::ImportGraph;

const PYTHON_SUFFIX: &str = ".py";

/// Returns each Python file with a site of unknown reach, and each Python file above the parse limit.
/// Such a file can import or read any file, so a change anywhere can change its behaviour.
pub fn tainted_python_files(graph: &ImportGraph) -> Vec<FileId> {
    graph
        .nodes()
        .filter(|node| node.path.as_str().ends_with(PYTHON_SUFFIX))
        .filter(|node| {
            node.annotations.has(&NON_LITERAL_IMPORTS)
                || node.annotations.get(&PYTHON_OVERSIZED).unwrap_or_default()
        })
        .map(|node| node.file_id)
        .collect()
}

/// Adds each file that reaches a tainted Python file to `affected`.
/// The caller calls it only for a non-empty change, because each change can reach a tainted file.
pub fn add_files_that_reach_taint(affected: &mut AffectedSet, graph: &ImportGraph) {
    let tainted = tainted_python_files(graph);
    if tainted.is_empty() {
        return;
    }
    let reaching = AffectedSet::compute(&tainted, graph);
    affected.union_extend(reaching.all_files().iter().copied());
}
