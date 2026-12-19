//! Built-in plugin for pytest.
//!
//! pytest loads conftest.py files, plugins and config files that no import statement names.
//! The plugin adds an edge from each test file to these files and gives the
//! `soll affected pytest` projection.

mod manifest;
mod projection;
mod reducer;

use std::collections::HashSet;
use std::path::Path;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::error::Diagnostic;
use soll_core::Vfs;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::python::SysPathLookup;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use soll_pytest_config::PytestProjects;

use crate::traits::{Plugin, ProjectionContext, ReducerPhase};

const REPOSITORY_ROOT_ON_SYS_PATH: &str = ".";

/// Annotation key on each file that a pytest run collects.
/// The value has the rootdir of each project entry that lists the file.
/// The projection reads it, because a graph from the cache has no pytest configuration.
pub const PYTEST_TEST: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.test", TypeTag::VecString);

/// Annotation key on the config file that governs a pytest project.
///
/// The value is false when soll cannot read the file. The tests of that project are then not known.
pub const PYTEST_CONFIG_PARSED: AnnotationKey<bool> =
    AnnotationKey::new("python.pytest_config_parsed", TypeTag::Bool);

/// Annotation key on each conftest.py that a full pytest run loads for its session.
/// The value has the rootdir of each project entry whose run loads it.
/// The projection names it in `args`, because a run of only the selected files skips it.
pub const PYTEST_SESSION_CONFTEST: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.pytest_session_conftest", TypeTag::VecString);

/// Annotation key on each test file and session conftest.py that assigns `pytest_plugins`.
/// A plugin acts only on the tests that pytest collects after it imports the declaring module.
/// The projection runs a declaring test file with each selection of its entry.
pub const PYTEST_DECLARES_PLUGINS: AnnotationKey<bool> =
    AnnotationKey::new("python.pytest_declares_plugins", TypeTag::Bool);

/// Annotation key on the config file that governs a pytest project.
/// The value has the initial paths of its full run in pytest's order: addopts paths, else testpaths.
/// The projection orders the test files like the collection of the full run.
pub const PYTEST_COLLECTION_ROOTS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.pytest_collection_roots", TypeTag::VecString);

/// Annotation key on each session conftest.py that a full run loads only during collection.
/// The value has the rootdir of each such run. A path argument loads it earlier, at startup.
pub const PYTEST_NESTED_CONFTEST: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.pytest_nested_conftest", TypeTag::VecString);

/// Annotation key on each session conftest.py with the startup hooks that it defines.
/// pytest calls `pytest_addoption` and `pytest_configure` when it loads the conftest.
pub const PYTEST_STARTUP_HOOKS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("python.pytest_startup_hooks", TypeTag::VecString);

/// Annotation key on a `setup.py` that declares `pytest11` entry points.
/// soll does not read them, so each run of its project loads plugins that soll does not know.
/// The projection runs all tests of each such project.
pub const PYTEST_UNREAD_ENTRY_POINTS: AnnotationKey<bool> =
    AnnotationKey::new("python.pytest_unread_entry_points", TypeTag::Bool);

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
