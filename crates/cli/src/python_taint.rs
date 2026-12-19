//! Taint of the Python files that soll cannot analyse.

use std::collections::{HashMap, HashSet};

use soll_core::FileId;
use soll_facts::custom::non_literal::NON_LITERAL_IMPORTS;
use soll_facts::python::{is_python_or_doctest_text, PYTHON_OVERSIZED};
use soll_graph::affected::AffectedSet;
use soll_graph::types::FileNode;
use soll_graph::ImportGraph;
use soll_parser::python::{
    PythonFixtureValue, PythonSiteClass, PythonSiteKind, PYTHON_COMPUTED_FIXTURE_NAMES,
    PYTHON_FIXTURES, PYTHON_PARAMETRIZED, PYTHON_SITES, PYTHON_TEMP_PARAM_USES,
};
use soll_plugin::builtins::pytest::PYTEST_TEST;

/// Returns each Python file and doctest text file with a site of unknown reach, each Python file
/// above the parse limit, and each file that a pytest run collects with an unresolved reader call.
/// Such a file can import or read any file, so a change anywhere can change its behaviour.
pub fn tainted_python_files(graph: &ImportGraph) -> Vec<FileId> {
    let fixtures = TemporaryFixtures::of(graph);
    graph
        .nodes()
        .filter(|node| is_python_or_doctest_text(node.path.as_str()))
        .filter(|node| {
            node.annotations.has(&NON_LITERAL_IMPORTS)
                || node.annotations.get(&PYTHON_OVERSIZED).unwrap_or_default()
                || is_collected_with_an_unresolved_read(node)
                || fixtures.has_an_unresolved_parameter_site(node)
                || fixtures.uses_a_repository_bound_temporary_name(node)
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
