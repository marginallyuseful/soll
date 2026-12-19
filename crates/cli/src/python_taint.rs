//! Taint of the Python files that soll cannot analyse.

use soll_core::FileId;
use soll_facts::custom::non_literal::NON_LITERAL_IMPORTS;
use soll_facts::python::{is_python_or_doctest_text, PYTHON_OVERSIZED};
use soll_graph::affected::AffectedSet;
use soll_graph::types::FileNode;
use soll_graph::ImportGraph;
use soll_parser::python::{PythonSiteClass, PythonSiteKind, PYTHON_SITES};
use soll_plugin::builtins::pytest::PYTEST_TEST;

/// Returns each Python file and doctest text file with a site of unknown reach, each Python file
/// above the parse limit, and each file that a pytest run collects with an unresolved reader call.
/// Such a file can import or read any file, so a change anywhere can change its behaviour.
pub fn tainted_python_files(graph: &ImportGraph) -> Vec<FileId> {
    graph
        .nodes()
        .filter(|node| is_python_or_doctest_text(node.path.as_str()))
        .filter(|node| {
            node.annotations.has(&NON_LITERAL_IMPORTS)
                || node.annotations.get(&PYTHON_OVERSIZED).unwrap_or_default()
                || is_collected_with_an_unresolved_read(node)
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

fn is_collected_with_an_unresolved_read(node: &FileNode) -> bool {
    node.annotations.has(&PYTEST_TEST)
        && node
            .annotations
            .get(&PYTHON_SITES)
            .unwrap_or_default()
            .iter()
            .any(|site| {
                site.kind == PythonSiteKind::ReaderUnresolved
                    && !matches!(
                        site.class,
                        Some(PythonSiteClass::Bounded(_) | PythonSiteClass::Param { .. })
                    )
            })
}
