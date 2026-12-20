//! Taint of the Python files that soll cannot analyse.

use std::collections::{HashMap, HashSet};

use soll_core::FileId;
use soll_facts::custom::non_literal::NON_LITERAL_IMPORTS;
use soll_facts::python::{is_python_or_doctest_text, PYTHON_OVERSIZED};
use soll_graph::affected::{AffectedSet, SelectionTask};
use soll_graph::reducer::builtins::python::PYTHON_DIRECTORY_DEPENDENCIES;
use soll_graph::types::FileNode;
use soll_graph::ImportGraph;
use soll_parser::python::{
    PythonFixtureValue, PythonSiteClass, PythonSiteKind, PYTHON_COMPUTED_FIXTURE_NAMES,
    PYTHON_FIXTURES, PYTHON_PARAMETRIZED, PYTHON_SITES, PYTHON_TEMP_PARAM_USES,
};
use soll_plugin::builtins::pytest::PYTEST_TEST;

/// Returns each Python file and doctest text file with a site of unknown reach, each Python file
/// above the parse limit, and each collected or fixture-defining file with an unresolved reader call.
/// Such a file can import or read any file, so a change anywhere can change its behaviour.
#[allow(clippy::disallowed_methods)]
pub fn tainted_python_files(graph: &ImportGraph) -> Vec<FileId> {
    let fixtures = TemporaryFixtures::of(graph);
    graph
        .nodes()
        .filter(|node| is_python_or_doctest_text(node.path.as_str()))
        .filter(|node| {
            node.annotations.has(&NON_LITERAL_IMPORTS)
                || node.annotations.get(&PYTHON_OVERSIZED).unwrap_or_default()
                || fixtures.is_test_code_with_an_unresolved_read(node)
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
    let reaching = AffectedSet::compute(&tainted, graph, SelectionTask::Typecheck);
    affected.union_extend(reaching.all_files().iter().copied());
}

/// The Python files that read a directory as a whole, by directory.
/// The Python reducer records such a directory as an annotation instead of one edge for each file below it.
pub struct DirectoryDependents {
    readers_by_directory: HashMap<String, Vec<FileId>>,
}

impl DirectoryDependents {
    /// Collects the directory dependencies of each graph node once.
    pub fn of(graph: &ImportGraph) -> Self {
        let mut readers_by_directory: HashMap<String, Vec<FileId>> = HashMap::new();
        #[allow(clippy::disallowed_methods)]
        for node in graph.nodes() {
            for directory in node
                .annotations
                .get(&PYTHON_DIRECTORY_DEPENDENCIES)
                .unwrap_or_default()
            {
                readers_by_directory
                    .entry(directory)
                    .or_default()
                    .push(node.file_id);
            }
        }
        Self {
            readers_by_directory,
        }
    }

    /// Returns true when a file reads a directory above `path`.
    pub fn covers(&self, path: &str) -> bool {
        self.readers_of(path).next().is_some()
    }

    /// Adds each file that reads a directory above an affected file or above one of `paths_without_node`,
    /// and the files that reach such a reader, to `affected`. It repeats until no reader is new.
    pub fn add_readers(
        &self,
        affected: &mut AffectedSet,
        graph: &ImportGraph,
        paths_without_node: &[String],
    ) {
        if self.readers_by_directory.is_empty() {
            return;
        }
        let affected_paths: Vec<String> = affected
            .all_files()
            .iter()
            .filter_map(|file| graph.node(*file))
            .map(|node| node.path.as_str().to_string())
            .collect();
        let mut pending: Vec<String> = paths_without_node
            .iter()
            .cloned()
            .chain(affected_paths)
            .collect();
        loop {
            let readers: Vec<FileId> = pending
                .iter()
                .flat_map(|path| self.readers_of(path))
                .filter(|reader| !affected.is_affected(*reader))
                .collect::<HashSet<FileId>>()
                .into_iter()
                .collect();
            if readers.is_empty() {
                return;
            }
            let reached: Vec<FileId> =
                AffectedSet::compute(&readers, graph, SelectionTask::Typecheck)
                    .all_files()
                    .iter()
                    .copied()
                    .filter(|file| !affected.is_affected(*file))
                    .collect();
            pending = reached
                .iter()
                .filter_map(|file| graph.node(*file))
                .map(|node| node.path.as_str().to_string())
                .collect();
            affected.union_extend(reached);
        }
    }

    fn readers_of<'d>(&'d self, path: &'d str) -> impl Iterator<Item = FileId> + 'd {
        directories_above(path)
            .filter_map(|directory| self.readers_by_directory.get(directory))
            .flatten()
            .copied()
    }
}

fn directories_above(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |current| {
        (!current.is_empty()).then(|| current.rsplit_once('/').map_or("", |(parent, _)| parent))
    })
    .skip(1)
}

fn is_test_code(node: &FileNode) -> bool {
    node.annotations.has(&PYTEST_TEST) || node.annotations.has(&PYTHON_FIXTURES)
}

const BUILTIN_TEMPORARY_NAMES: [&str; 4] =
    ["tmp_path", "tmp_path_factory", "tmpdir", "tmpdir_factory"];

/// The fixture names whose every repository definition gives a temporary path.
/// A read through a parameter with such a name, or with a built-in temporary name, does not taint a file.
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

    fn is_temporary_name(&self, name: &str) -> bool {
        let is_unbound_builtin =
            BUILTIN_TEMPORARY_NAMES.contains(&name) && !self.bound_builtin_names.contains(name);
        self.names.contains(name) || is_unbound_builtin
    }

    fn is_test_code_with_an_unresolved_read(&self, node: &FileNode) -> bool {
        is_test_code(node)
            && node
                .annotations
                .get(&PYTHON_SITES)
                .unwrap_or_default()
                .iter()
                .any(|site| {
                    site.kind == PythonSiteKind::ReaderUnresolved
                        && !self.has_a_known_reach(site.class.as_ref())
                })
    }

    fn has_a_known_reach(&self, class: Option<&PythonSiteClass>) -> bool {
        match class {
            Some(PythonSiteClass::Bounded(_)) => true,
            Some(PythonSiteClass::Param { parameter, .. }) => self.is_temporary_name(parameter),
            _ => false,
        }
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
    use soll_core::{Annotations, Interner, RootRelativePath};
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

        let tainted: Vec<&str> = tainted_python_files(&graph)
            .into_iter()
            .filter_map(|file| graph.node(file))
            .map(|node| node.path.as_str())
            .collect();

        assert_eq!(tainted, [UNBOUNDED_READER]);
    }
}
