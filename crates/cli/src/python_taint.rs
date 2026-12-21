//! Taint of the Python files that soll cannot analyse.

use std::collections::{HashMap, HashSet};

use soll_core::{AnnotationKey, FileId};
use soll_facts::custom::non_literal::NON_LITERAL_IMPORTS;
use soll_facts::python::{is_python_or_doctest_text, PYTHON_OVERSIZED};
use soll_graph::affected::{AffectedSet, SelectionTask};
use soll_graph::types::{EdgeKind, FileNode};
use soll_graph::ImportGraph;
use soll_parser::python::{
    PythonFixtureValue, PythonSiteClass, PythonSiteKind, PythonTestLiteral,
    PYTHON_COMPUTED_FIXTURE_NAMES, PYTHON_FIXTURES, PYTHON_HELPER_BODIES, PYTHON_PARAMETRIZED,
    PYTHON_SITES, PYTHON_TEMP_PARAM_USES, PYTHON_TEST_BODIES,
};
use soll_plugin::builtins::pytest::PYTEST_TEST;

/// The tainted Python files, split by the place where the taint runs.
pub struct TaintedFiles {
    /// Files with a site that runs when pytest imports the file, or with a taint that has no known place.
    pub at_import_time: Vec<FileId>,
    /// Files whose every site is inside a test function or a test-time helper that pytest calls after collection.
    pub in_test_functions_only: Vec<FileId>,
}

/// Returns each Python file and doctest text file with a site of unknown reach, each Python file
/// above the parse limit, and each collected or fixture-defining file with an unresolved reader call.
/// Such a file can import or read any file, so a change anywhere can change its behaviour.
/// The result splits the files by the place of their sites.
/// A site counts as a test function site only when it lies inside the body of a test function or a test-time helper.
/// Every other site, and every taint without a site, counts as import time.
#[allow(clippy::disallowed_methods)]
pub fn tainted_python_files_by_scope(graph: &ImportGraph) -> TaintedFiles {
    let fixtures = TemporaryFixtures::of(graph);
    let mut tainted = TaintedFiles {
        at_import_time: Vec::new(),
        in_test_functions_only: Vec::new(),
    };
    for node in graph
        .nodes()
        .filter(|node| is_python_or_doctest_text(node.path.as_str()))
    {
        match taint_scope(node, &fixtures, graph) {
            Some(TaintScope::ImportTime) => tainted.at_import_time.push(node.file_id),
            Some(TaintScope::TestFunctionsOnly) => {
                tainted.in_test_functions_only.push(node.file_id)
            }
            None => {}
        }
    }
    tainted
}

/// Adds each file that reaches a tainted Python file to `affected`.
/// A file with taint in test-time bodies only does not reach through the plugin declaration edge,
/// because pytest calls a test function after it collected the session.
/// The caller calls it only for a non-empty change, because each change can reach a tainted file.
pub fn add_files_that_reach_taint(affected: &mut AffectedSet, graph: &ImportGraph) {
    let tainted = tainted_python_files_by_scope(graph);
    if !tainted.at_import_time.is_empty() {
        let reaching =
            AffectedSet::compute(&tainted.at_import_time, graph, SelectionTask::Typecheck);
        affected.union_extend(reaching.all_files().iter().copied());
    }
    affected.union_extend(files_reaching_past_declarations(
        graph,
        &tainted.in_test_functions_only,
    ));
}

fn files_reaching_past_declarations(graph: &ImportGraph, tainted: &[FileId]) -> HashSet<FileId> {
    let tainted_here: HashSet<FileId> = tainted.iter().copied().collect();
    let mut reaching = tainted_here.clone();
    let mut pending = tainted.to_vec();
    while let Some(file) = pending.pop() {
        let skips_declarations = tainted_here.contains(&file);
        for edge in graph.imported_by(file) {
            if skips_declarations && edge.kind == EdgeKind::PluginDeclaration {
                continue;
            }
            if reaching.insert(edge.from) {
                pending.push(edge.from);
            }
        }
    }
    reaching
}

enum TaintScope {
    ImportTime,
    TestFunctionsOnly,
}

type Span = (u32, u32);

fn taint_scope(
    node: &FileNode,
    fixtures: &TemporaryFixtures,
    graph: &ImportGraph,
) -> Option<TaintScope> {
    let imports = non_literal_import_spans(node);
    let reads = unresolved_read_spans(node);
    let test_time_bodies = test_time_body_spans(node, graph);
    let is_outside_test_bodies = |span: &Span| !is_inside_any(&test_time_bodies, *span);
    let runs_at_import = node.annotations.get(&PYTHON_OVERSIZED).unwrap_or_default()
        || fixtures.has_an_unresolved_parameter_site(node)
        || fixtures.uses_a_repository_bound_temporary_name(node)
        || imports.iter().any(is_outside_test_bodies)
        || reads.iter().any(is_outside_test_bodies);
    if runs_at_import {
        Some(TaintScope::ImportTime)
    } else if imports.is_empty() && reads.is_empty() {
        None
    } else {
        Some(TaintScope::TestFunctionsOnly)
    }
}

fn is_inside_any(bodies: &[Span], (start, end): Span) -> bool {
    bodies
        .iter()
        .any(|(body_start, body_end)| *body_start <= start && end <= *body_end)
}

fn non_literal_import_spans(node: &FileNode) -> Vec<Span> {
    node.annotations
        .get(&NON_LITERAL_IMPORTS)
        .unwrap_or_default()
        .iter()
        .map(|site| (site.start, site.end))
        .collect()
}

fn test_time_body_spans(node: &FileNode, graph: &ImportGraph) -> Vec<Span> {
    if is_imported_by_another_file(node, graph) {
        return Vec::new();
    }
    let mut spans = body_spans(node, &PYTHON_TEST_BODIES);
    spans.extend(body_spans(node, &PYTHON_HELPER_BODIES));
    spans
}

fn body_spans(node: &FileNode, key: &AnnotationKey<Vec<PythonTestLiteral>>) -> Vec<Span> {
    node.annotations
        .get(key)
        .unwrap_or_default()
        .iter()
        .map(|body| (body.start, body.end))
        .collect()
}

fn is_imported_by_another_file(node: &FileNode, graph: &ImportGraph) -> bool {
    graph.imported_by(node.file_id).any(|edge| {
        edge.kind != EdgeKind::PluginDeclaration
            && graph
                .node(edge.from)
                .is_some_and(|importer| is_python_or_doctest_text(importer.path.as_str()))
    })
}

fn is_test_code(node: &FileNode) -> bool {
    node.annotations.has(&PYTEST_TEST) || node.annotations.has(&PYTHON_FIXTURES)
}

fn unresolved_read_spans(node: &FileNode) -> Vec<Span> {
    if !is_test_code(node) {
        return Vec::new();
    }
    node.annotations
        .get(&PYTHON_SITES)
        .unwrap_or_default()
        .iter()
        .filter(|site| {
            site.kind == PythonSiteKind::ReaderUnresolved
                && !matches!(site.class, Some(PythonSiteClass::Bounded(_)))
        })
        .map(|site| (site.start, site.end))
        .collect()
}

const BUILTIN_TEMPORARY_NAMES: [&str; 4] =
    ["tmp_path", "tmp_path_factory", "tmpdir", "tmpdir_factory"];

/// The fixture names whose every repository definition gives a temporary path.
/// A parametrize over the name or a computed fixture name anywhere in the repository disables the name.
/// A built-in temporary name that the repository binds is no longer temporary in any file.
struct TemporaryFixtures {
    names: HashSet<String>,
    bound_builtin_names: HashSet<String>,
}

impl TemporaryFixtures {
    fn of(graph: &ImportGraph) -> Self {
        let mut definitions: HashMap<String, Vec<PythonFixtureValue>> = HashMap::new();
        let mut parametrized = HashSet::new();
        let mut computed_names = false;
        #[allow(clippy::disallowed_methods)]
        for node in graph.nodes() {
            for (name, values) in node.annotations.get(&PYTHON_FIXTURES).unwrap_or_default() {
                let values = values.iter().map(|value| PythonFixtureValue::decode(value));
                definitions.entry(name).or_default().extend(values);
            }
            parametrized.extend(
                node.annotations
                    .get(&PYTHON_PARAMETRIZED)
                    .unwrap_or_default(),
            );
            computed_names |= node
                .annotations
                .get(&PYTHON_COMPUTED_FIXTURE_NAMES)
                .unwrap_or_default();
        }
        let bound_builtin_names = BUILTIN_TEMPORARY_NAMES
            .iter()
            .filter(|name| {
                computed_names || definitions.contains_key(**name) || parametrized.contains(**name)
            })
            .map(|name| name.to_string())
            .collect();
        if computed_names {
            return Self {
                names: HashSet::new(),
                bound_builtin_names,
            };
        }
        let names = definitions
            .keys()
            .filter(|name| !parametrized.contains(*name))
            .filter(|name| is_temporary(name, &definitions, &parametrized, &mut Vec::new()))
            .cloned()
            .collect();
        Self {
            names,
            bound_builtin_names,
        }
    }

    fn uses_a_repository_bound_temporary_name(&self, node: &FileNode) -> bool {
        node.annotations
            .get(&PYTHON_TEMP_PARAM_USES)
            .unwrap_or_default()
            .iter()
            .any(|name| self.bound_builtin_names.contains(name))
    }

    fn has_an_unresolved_parameter_site(&self, node: &FileNode) -> bool {
        node.annotations
            .get(&PYTHON_SITES)
            .unwrap_or_default()
            .iter()
            .any(|site| match &site.class {
                Some(PythonSiteClass::FixtureParam { parameter, .. }) => {
                    !self.names.contains(parameter)
                }
                _ => false,
            })
    }
}

fn is_temporary(
    name: &str,
    definitions: &HashMap<String, Vec<PythonFixtureValue>>,
    parametrized: &HashSet<String>,
    visiting: &mut Vec<String>,
) -> bool {
    let Some(values) = definitions.get(name) else {
        return false;
    };
    if parametrized.contains(name) || visiting.iter().any(|visited| visited == name) {
        return false;
    }
    visiting.push(name.to_string());
    let temporary = values.iter().all(|value| match value {
        PythonFixtureValue::Temporary => true,
        PythonFixtureValue::Parameter(parameter) => {
            is_temporary(parameter, definitions, parametrized, visiting)
        }
        PythonFixtureValue::Other => false,
    });
    visiting.pop();
    temporary
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::{Annotations, Interner, ModuleSpecifier, RootRelativePath};
    use soll_graph::types::FileEdge;
    use soll_parser::python::{PythonBound, PythonSite};

    const BOUNDED_READER: &str = "tests/test_bounded.py";
    const UNBOUNDED_READER: &str = "tests/test_unbounded.py";

    fn collected_test_with_reader(
        interner: &mut Interner,
        path: &str,
        class: PythonSiteClass,
    ) -> FileNode {
        let mut annotations = Annotations::new();
        annotations.set(&PYTEST_TEST, &vec![".".to_string()]);
        annotations.set(
            &PYTHON_SITES,
            &vec![PythonSite {
                kind: PythonSiteKind::ReaderUnresolved,
                class: Some(class),
                start: 0,
                end: 1,
                line: 1,
                column: 1,
            }],
        );
        FileNode {
            file_id: FileId::new(interner.intern(path)),
            path: RootRelativePath::new(path),
            annotations,
        }
    }

    #[test]
    fn bounded_reader_in_a_collected_test_file_does_not_taint() {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();
        let bounded = PythonSiteClass::Bounded(PythonBound::Prefix("data/".to_string()));
        for (path, class) in [
            (BOUNDED_READER, bounded),
            (UNBOUNDED_READER, PythonSiteClass::Unbounded),
        ] {
            graph.add_node(collected_test_with_reader(&mut interner, path, class));
        }

        let tainted = tainted_python_files_by_scope(&graph);

        assert_eq!(paths(&graph, tainted.at_import_time), [UNBOUNDED_READER]);
        assert!(tainted.in_test_functions_only.is_empty());
    }

    const GUARD: &str = "tests/test_guard.py";
    const DECLARING_ONLY: &str = "tests/test_declaring_only.py";
    const OTHER: &str = "tests/test_other.py";
    const IMPORTER: &str = "tests/test_importer.py";
    const JAVASCRIPT_SCAN: &str = "web/read.test.mjs";

    fn with_test_body(mut node: FileNode, start: u32, end: u32) -> FileNode {
        node.annotations.set(
            &PYTHON_TEST_BODIES,
            &vec![PythonTestLiteral {
                value: "test_x".to_string(),
                start,
                end,
            }],
        );
        node
    }

    fn with_helper_body(mut node: FileNode, start: u32, end: u32) -> FileNode {
        node.annotations.set(
            &PYTHON_HELPER_BODIES,
            &vec![PythonTestLiteral {
                value: "seed".to_string(),
                start,
                end,
            }],
        );
        node
    }

    fn plain_node(interner: &mut Interner, path: &str) -> FileNode {
        FileNode {
            file_id: FileId::new(interner.intern(path)),
            path: RootRelativePath::new(path),
            annotations: Annotations::new(),
        }
    }

    fn paths(graph: &ImportGraph, files: impl IntoIterator<Item = FileId>) -> Vec<String> {
        let mut paths: Vec<String> = files
            .into_iter()
            .filter_map(|file| graph.node(file))
            .map(|node| node.path.as_str().to_string())
            .collect();
        paths.sort();
        paths
    }

    #[test]
    fn reader_inside_a_test_body_taints_in_test_functions_only() {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();
        let inside = collected_test_with_reader(&mut interner, GUARD, PythonSiteClass::Unbounded);
        graph.add_node(with_test_body(inside, 0, 5));
        let outside = collected_test_with_reader(&mut interner, OTHER, PythonSiteClass::Unbounded);
        graph.add_node(with_test_body(outside, 1, 5));

        let tainted = tainted_python_files_by_scope(&graph);

        assert_eq!(paths(&graph, tainted.in_test_functions_only), [GUARD]);
        assert_eq!(paths(&graph, tainted.at_import_time), [OTHER]);
    }

    const KINDS_OF_OTHER_EDGES: [EdgeKind; 5] = [
        EdgeKind::Resolved,
        EdgeKind::Unresolved,
        EdgeKind::TypeOnly,
        EdgeKind::Dynamic,
        EdgeKind::SideEffect,
    ];

    fn graph_with_edge_into_guard(from: &str, kind: EdgeKind) -> ImportGraph {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();
        let guard =
            collected_test_with_reader(&mut interner, DECLARING_ONLY, PythonSiteClass::Unbounded);
        graph.add_node(with_test_body(guard, 0, 5));
        graph.add_node(plain_node(&mut interner, from));
        graph.add_edge(FileEdge {
            from: FileId::new(interner.intern(from)),
            to: FileId::new(interner.intern(DECLARING_ONLY)),
            kind,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
        graph
    }

    fn files_reaching_taint(graph: &ImportGraph) -> Vec<String> {
        let mut affected = AffectedSet::compute(&[], graph, SelectionTask::Typecheck);
        add_files_that_reach_taint(&mut affected, graph);
        paths(graph, affected.all_files().iter().copied())
    }

    #[test]
    fn reach_of_test_function_taint_skips_the_declaration_edge() {
        let graph = graph_with_edge_into_guard(OTHER, EdgeKind::PluginDeclaration);

        assert_eq!(files_reaching_taint(&graph), [DECLARING_ONLY]);
    }

    #[test]
    fn reach_of_test_function_taint_crosses_each_other_edge_kind_without_a_specifier() {
        for kind in KINDS_OF_OTHER_EDGES {
            let graph = graph_with_edge_into_guard(OTHER, kind);

            assert_eq!(
                files_reaching_taint(&graph),
                [DECLARING_ONLY, OTHER],
                "edge kind {kind:?}"
            );
        }
    }

    #[test]
    fn declaration_edge_does_not_make_a_file_imported_by_another_file() {
        let graph = graph_with_edge_into_guard(OTHER, EdgeKind::PluginDeclaration);

        let tainted = tainted_python_files_by_scope(&graph);

        assert_eq!(
            paths(&graph, tainted.in_test_functions_only),
            [DECLARING_ONLY]
        );
        assert!(tainted.at_import_time.is_empty());
    }

    #[test]
    fn each_other_edge_kind_without_a_specifier_makes_a_file_imported_by_another_file() {
        for kind in KINDS_OF_OTHER_EDGES {
            let graph = graph_with_edge_into_guard(OTHER, kind);

            let tainted = tainted_python_files_by_scope(&graph);

            assert_eq!(
                paths(&graph, tainted.at_import_time),
                [DECLARING_ONLY],
                "edge kind {kind:?}"
            );
            assert!(
                tainted.in_test_functions_only.is_empty(),
                "edge kind {kind:?}"
            );
        }
    }

    #[test]
    fn javascript_scan_edge_does_not_make_a_file_imported_by_another_python_file() {
        let graph = graph_with_edge_into_guard(JAVASCRIPT_SCAN, EdgeKind::Resolved);

        let tainted = tainted_python_files_by_scope(&graph);

        assert_eq!(
            paths(&graph, tainted.in_test_functions_only),
            [DECLARING_ONLY]
        );
        assert_eq!(
            files_reaching_taint(&graph),
            [DECLARING_ONLY, JAVASCRIPT_SCAN]
        );
    }

    fn graph_with_helper_read(
        interner: &mut Interner,
        importer: Option<(&str, EdgeKind)>,
    ) -> ImportGraph {
        let mut graph = ImportGraph::new();
        let guard = collected_test_with_reader(interner, GUARD, PythonSiteClass::Unbounded);
        graph.add_node(with_helper_body(guard, 0, 5));
        if let Some((path, kind)) = importer {
            graph.add_node(plain_node(interner, path));
            graph.add_edge(FileEdge {
                from: FileId::new(interner.intern(path)),
                to: FileId::new(interner.intern(GUARD)),
                kind,
                is_type_only: false,
                symbol_flow: None,
                raw_specifier: Some(ModuleSpecifier::new(interner.intern(GUARD))),
            });
        }
        graph
    }

    #[test]
    fn read_inside_a_helper_body_taints_in_test_functions_only_without_an_importer() {
        let mut interner = Interner::new();
        let graph = graph_with_helper_read(&mut interner, None);

        let tainted = tainted_python_files_by_scope(&graph);

        assert_eq!(paths(&graph, tainted.in_test_functions_only), [GUARD]);
        assert!(tainted.at_import_time.is_empty());
    }

    #[test]
    fn read_inside_a_helper_body_taints_at_import_time_when_another_file_imports_the_file() {
        let mut interner = Interner::new();
        let graph = graph_with_helper_read(&mut interner, Some((IMPORTER, EdgeKind::Resolved)));

        let tainted = tainted_python_files_by_scope(&graph);

        assert_eq!(paths(&graph, tainted.at_import_time), [GUARD]);
        assert!(tainted.in_test_functions_only.is_empty());
    }

    #[test]
    fn read_inside_a_helper_body_ignores_a_javascript_reader_of_the_file() {
        let mut interner = Interner::new();
        let graph =
            graph_with_helper_read(&mut interner, Some((JAVASCRIPT_SCAN, EdgeKind::Resolved)));

        let tainted = tainted_python_files_by_scope(&graph);

        assert_eq!(paths(&graph, tainted.in_test_functions_only), [GUARD]);
        assert!(tainted.at_import_time.is_empty());
    }
}
