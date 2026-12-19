//! Built-in plugin for pytest.
//!
//! pytest loads conftest.py files, plugins and config files that no import statement names.
//! The plugin adds an edge from each test file to these files and gives the
//! `soll affected pytest` projection.

mod manifest;
mod projection;
mod reducer;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::error::Diagnostic;
use soll_core::{FileId, Interner, Vfs};
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::python::SysPathLookup;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use soll_graph::ImportGraph;
use soll_pytest_config::PytestProjects;

use crate::traits::{Plugin, ProjectionContext, ReducerPhase};

const REPOSITORY_ROOT_ON_SYS_PATH: &str = ".";

/// Annotation key on each file that a pytest run collects.
/// The value has the rootdir of each project entry that lists the file.
/// The projection reads it, because a graph from the cache has no pytest configuration.
pub const PYTEST_TEST: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.test", TypeTag::VecString);

/// Annotation key on each test file that a run collects from outside its rootdir.
/// The value maps the rootdir of the entry to the node id of the file in that run.
/// A file below more than one initial path of the run has no node id, because pytest 8 and 9 differ there.
pub const PYTEST_NODE_ID_OUTSIDE_ROOTDIR: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new(
        "python.pytest_node_id_outside_rootdir",
        TypeTag::HashMapStringString,
    );

/// Annotation key on the config file that governs a pytest project.
///
/// The value is false when soll cannot read the file. The tests of that project are then not known.
pub const PYTEST_CONFIG_PARSED: AnnotationKey<bool> =
    AnnotationKey::new("python.pytest_config_parsed", TypeTag::Bool);

/// Annotation key on the governing config file whose `addopts` enable pytest-mypy.
/// The value is the option that enables it. pytest-mypy adds one status item that fails on a mypy error in any checked file.
/// No selection below the full run is correct for such an entry, so the projection runs all tests of it.
pub const PYTEST_CHECKER_PLUGIN: AnnotationKey<String> =
    AnnotationKey::new("python.pytest_checker_plugin", TypeTag::String);

/// Annotation key on each conftest.py that a full pytest run loads for its session.
/// The value has the rootdir of each project entry whose run loads it.
/// The projection reads it to find the entries that load an after-deselect hook.
pub const PYTEST_SESSION_CONFTEST: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.pytest_session_conftest", TypeTag::VecString);

/// Annotation key on each Python file that defines a hook that sees the item list after deselection.
/// A CI run with `--deselect` gives such a hook another item list than the full run.
/// The projection runs all tests of each entry whose run can load the file.
pub const PYTEST_AFTER_DESELECT_HOOK: AnnotationKey<bool> =
    AnnotationKey::new("python.pytest_after_deselect_hook", TypeTag::Bool);

/// Annotation key on a manifest with `pytest11` declarations that soll does not resolve to modules.
/// pytest loads an installed `pytest11` plugin in each run of the environment.
/// soll does not model environments, so the projection runs all tests of each entry.
pub const PYTEST_UNREAD_ENTRY_POINTS: AnnotationKey<bool> =
    AnnotationKey::new("python.pytest_unread_entry_points", TypeTag::Bool);

/// Annotation key on a changed `pyproject.toml`, `setup.cfg` or `setup.py` that can declare `pytest11`
/// entry points in its old or new state. Such a file has the reach of an installed plugin,
/// so the projection runs all tests of each entry.
pub const PYTEST_CHANGED_ENTRY_POINTS: AnnotationKey<bool> =
    AnnotationKey::new("python.pytest_changed_entry_points", TypeTag::Bool);

/// Annotation key on a file that an unread `pytest11` declaration names, such as `ep.cfg` of
/// `entry_points = file: ep.cfg`. A change to the file counts as a change of entry points.
pub const PYTEST_ENTRY_POINT_REFERENCE: AnnotationKey<bool> =
    AnnotationKey::new("python.pytest_entry_point_reference", TypeTag::Bool);

/// Marks each changed entry-point manifest whose old or new text can declare `pytest11` entry points,
/// and each changed file that an unread declaration names.
/// `old_text` reads the file at the base revision and `new_text` reads it now. `None` means no file.
/// The caller reads the texts, because the graph has no base revision.
pub fn mark_changed_entry_point_manifests(
    graph: &mut ImportGraph,
    interner: &Interner,
    changed_paths: &[String],
    old_text: &dyn Fn(&str) -> Option<String>,
    new_text: &dyn Fn(&str) -> Option<String>,
) {
    for path in changed_paths {
        let Some(node) = interner
            .lookup(path)
            .and_then(|id| graph.node_mut(FileId::new(id)))
        else {
            continue;
        };
        let declares = node.annotations.has(&PYTEST_ENTRY_POINT_REFERENCE)
            || (manifest::is_entry_point_manifest(path)
                && [old_text(path), new_text(path)]
                    .iter()
                    .flatten()
                    .any(|text| manifest::can_declare_entry_points(path, text)));
        if declares {
            node.annotations.set(&PYTEST_CHANGED_ENTRY_POINTS, &true);
        }
    }
}

const UNKNOWN_ADDOPTS_OPTION: &str = "pytest configuration: addopts: soll does not know the option";

/// Returns true for a diagnostic that does not change the selection of tests.
/// The CLI lists it as a warning, so `--strict` does not fail on it.
pub fn is_selection_neutral(diagnostic: &Diagnostic) -> bool {
    diagnostic.message.starts_with(UNKNOWN_ADDOPTS_OPTION)
}

/// Reads the pytest configuration and returns the lookup from a file to the directories that
/// pytest puts on `sys.path` for it. The Python reducer uses these directories as import roots.
pub fn sys_path_lookup(root: &Path, tracked: &[&str], vfs: &dyn Vfs) -> SysPathLookup {
    let tracked: Vec<String> = tracked.iter().map(|path| path.to_string()).collect();
    let projects = PytestProjects::discover(vfs, root, &tracked);
    Box::new(move |path| sys_path_of(&projects, path))
}

fn sys_path_of(projects: &PytestProjects, path: &str) -> Vec<String> {
    projects
        .sys_path_roots(path)
        .into_iter()
        .map(|directory| {
            if directory == REPOSITORY_ROOT_ON_SYS_PATH {
                String::new()
            } else {
                directory
            }
        })
        .collect()
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _name)| parent)
}

fn ancestors(directory: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(directory), |&directory| {
        (!directory.is_empty()).then(|| parent(directory))
    })
}

/// Built-in plugin for pytest.
///
/// Its reducer runs after the Python reducer. Its affected projection lists the test files
/// to run for each pytest project, relative to the rootdir of the project.
#[derive(Debug)]
pub struct PytestPlugin;

impl Plugin for PytestPlugin {
    fn name(&self) -> &str {
        "pytest"
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![]
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![Box::new(reducer::PytestReducer)]
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }

    fn affected_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        projection::affected_tests(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::PluginRegistry;

    #[test]
    fn name_returns_pytest() {
        assert_eq!(PytestPlugin.name(), "pytest");
    }

    #[test]
    fn pytest_plugin_gives_one_graph_reducer_named_pytest() {
        let enabled = HashSet::new();

        let reducers = PytestPlugin.graph_reducers(&enabled);

        assert_eq!(reducers.len(), 1);
        assert_eq!(reducers[0].name(), "Pytest");
        assert!(PytestPlugin.features().is_empty());
        assert!(PytestPlugin.fact_collectors(&enabled).is_empty());
        assert!(PytestPlugin.specifier_reducers(&enabled).is_empty());
        assert!(PytestPlugin.enrichment_reducers(&enabled).is_empty());
    }

    #[test]
    fn default_registry_runs_the_pytest_reducer_after_the_python_reducer() {
        let registry = PluginRegistry::new().with_defaults();

        let names: Vec<String> = registry
            .graph_reducers()
            .iter()
            .map(|reducer| reducer.name().to_string())
            .collect();
        let python = names.iter().position(|name| name == "Python");
        let pytest = names.iter().position(|name| name == "Pytest");

        assert!(python.is_some());
        assert!(python < pytest, "{names:?}");
    }
}
