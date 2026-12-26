//! Built-in plugin for pytest.
//!
//! pytest loads conftest.py files, plugins and config files that no import statement names.
//! The plugin adds an edge from each test file to these files and gives the
//! `soll affected pytest` projection.

mod manifest;
mod projection;
mod reducer;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::category::{FileCategory, Language};
use soll_core::error::Diagnostic;
use soll_core::{FileId, Interner, Vfs};
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::python::SysPathLookup;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use soll_graph::ImportGraph;
use soll_pytest_config::{PytestProjects, SysPathPart};
use soll_resolver::python_index::{PythonRootGroup, PythonRootSet};

use crate::traits::{Plugin, ProjectionContext, ReducerPhase};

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

/// Annotation key on a test file that a `--doctest-glob` collects with a suffix that soll does not read.
/// soll cannot see the imports of the file, so the projection runs all tests of each entry that collects it.
pub const PYTEST_UNREAD_DOCTEST_FILE: AnnotationKey<bool> =
    AnnotationKey::new("python.pytest_unread_doctest_file", TypeTag::Bool);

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
        || diagnostic.code == soll_core::ErrorCode::MissingRunFile
}

/// Returns true for a diagnostic of the Python and pytest pipeline: its file is a Python file,
/// a doctest text file or a pytest configuration file. The CLI gives only these diagnostics the name of their code.
pub fn is_python_report(diagnostic: &Diagnostic) -> bool {
    diagnostic.file.as_deref().is_some_and(|file| {
        FileCategory::from_path(Path::new(file)) == FileCategory::Source(Language::Python)
            || soll_facts::python::is_python_or_doctest_text(file)
            || reducer::is_config_file(file)
    })
}

type SysPathKey = (String, Vec<usize>);

/// Reads the pytest configuration and returns the lookup from a file to the directories that
/// pytest puts on `sys.path` for it. The Python reducer uses these directories as import roots.
pub fn sys_path_lookup(
    root: &Path,
    tracked: &[&str],
    vfs: &dyn Vfs,
    cache: &mut ReducerCache,
) -> SysPathLookup {
    let tracked: Vec<String> = tracked.iter().map(|path| path.to_string()).collect();
    let projects = PytestProjects::discover(vfs, root, &tracked);
    let projects = Rc::new(projects);
    cache.insert(ProjectsOfBuild(Some(DiscoveredProjects {
        root: root.to_path_buf(),
        tracked,
        projects: Rc::clone(&projects),
    })));
    let shared: RefCell<HashMap<SysPathKey, PythonRootSet>> = RefCell::default();
    let sessions: RefCell<HashMap<String, Rc<PythonRootGroup>>> = RefCell::default();
    Box::new(move |path| {
        let (directory, reaching) = projects.sys_path_key(path);
        let key = (directory.to_string(), reaching);
        if let Some(found) = shared.borrow().get(&key) {
            return found.clone();
        }
        let found = sys_path_groups(&projects, path, &mut sessions.borrow_mut());
        shared.borrow_mut().insert(key, found.clone());
        found
    })
}

struct DiscoveredProjects {
    root: PathBuf,
    tracked: Vec<String>,
    projects: Rc<PytestProjects>,
}

struct ProjectsOfBuild(Option<DiscoveredProjects>);

impl DiscoveredProjects {
    fn matches(&self, root: &Path, tracked: &[String]) -> bool {
        self.root == root && self.tracked == tracked
    }
}

/// Gives the projects that an earlier reducer of this build discovered for the same root and tracked paths.
/// It removes them from the cache, so that a later build reads the config files again.
fn take_projects(
    cache: &mut ReducerCache,
    vfs: &dyn Vfs,
    root: &Path,
    tracked: &[String],
) -> Rc<PytestProjects> {
    let stored = cache
        .get::<ProjectsOfBuild>()
        .and_then(|entry| entry.0.as_ref())
        .filter(|entry| entry.matches(root, tracked))
        .map(|entry| Rc::clone(&entry.projects));
    cache.insert(ProjectsOfBuild(None));
    stored.unwrap_or_else(|| Rc::new(PytestProjects::discover(vfs, root, tracked)))
}

fn sys_path_directories(projects: &PytestProjects, path: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    projects
        .sys_path_parts(path)
        .into_iter()
        .flat_map(|part| match part {
            SysPathPart::Own(directories) => directories,
            SysPathPart::Session { basedirs, .. } => basedirs.iter().cloned().collect(),
        })
        .filter(|directory| seen.insert(directory.clone()))
        .collect()
}

fn sys_path_groups(
    projects: &PytestProjects,
    path: &str,
    sessions: &mut HashMap<String, Rc<PythonRootGroup>>,
) -> PythonRootSet {
    let groups = projects
        .sys_path_parts(path)
        .into_iter()
        .map(|part| match part {
            SysPathPart::Own(directories) => Rc::new(PythonRootGroup::new(directories)),
            SysPathPart::Session {
                directory,
                basedirs,
            } => Rc::clone(sessions.entry(directory).or_insert_with(|| {
                Rc::new(PythonRootGroup::new(basedirs.iter().cloned().collect()))
            })),
        })
        .collect();
    PythonRootSet::new(groups)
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
    ) -> Result<Option<Box<dyn erased_serde::Serialize>>, String> {
        Ok(projection::affected_tests(ctx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::PluginRegistry;
    use soll_core::MemoryFs;

    fn repository() -> MemoryFs {
        let mut fs = MemoryFs::new();
        fs.add_file("/repo/pytest.ini", "[pytest]\ntestpaths = tests\n");
        fs.add_file("/repo/tests/test_a.py", "");
        fs
    }

    fn tracked() -> Vec<String> {
        vec!["pytest.ini".to_string(), "tests/test_a.py".to_string()]
    }

    fn discover_for_python(fs: &MemoryFs, cache: &mut ReducerCache) {
        let tracked = tracked();
        let tracked: Vec<&str> = tracked.iter().map(String::as_str).collect();
        let _lookup = sys_path_lookup(Path::new("/repo"), &tracked, fs, cache);
    }

    #[test]
    fn pytest_reducer_reuses_the_projects_that_the_python_reducer_discovered() {
        let fs = repository();
        let mut cache = ReducerCache::new();
        discover_for_python(&fs, &mut cache);
        let shared = cache
            .get::<ProjectsOfBuild>()
            .and_then(|entry| entry.0.as_ref())
            .map(|entry| Rc::clone(&entry.projects))
            .expect("the python reducer stores its projects");

        let reused = take_projects(&mut cache, &fs, Path::new("/repo"), &tracked());

        assert!(Rc::ptr_eq(&shared, &reused));
    }

    #[test]
    fn pytest_reducer_discovers_again_for_another_tracked_set() {
        let fs = repository();
        let mut cache = ReducerCache::new();
        discover_for_python(&fs, &mut cache);
        let shared = cache
            .get::<ProjectsOfBuild>()
            .and_then(|entry| entry.0.as_ref())
            .map(|entry| Rc::clone(&entry.projects))
            .expect("the python reducer stores its projects");
        let mut other_tracked = tracked();
        other_tracked.push("tests/test_b.py".to_string());

        let rediscovered = take_projects(&mut cache, &fs, Path::new("/repo"), &other_tracked);

        assert!(!Rc::ptr_eq(&shared, &rediscovered));
        assert!(rediscovered.is_test_file("tests/test_b.py"));
    }

    #[test]
    fn pytest_reducer_takes_the_projects_once_so_the_next_build_discovers_again() {
        let fs = repository();
        let mut cache = ReducerCache::new();
        discover_for_python(&fs, &mut cache);
        let first = take_projects(&mut cache, &fs, Path::new("/repo"), &tracked());

        let second = take_projects(&mut cache, &fs, Path::new("/repo"), &tracked());

        assert!(!Rc::ptr_eq(&first, &second));
    }

    fn projects_of(files: &[(&str, &str)]) -> PytestProjects {
        let mut fs = MemoryFs::new();
        for (path, content) in files {
            fs.add_file(&format!("/repo/{path}"), content);
        }
        let tracked: Vec<String> = files.iter().map(|(path, _)| path.to_string()).collect();
        PytestProjects::discover(&fs, Path::new("/repo"), &tracked)
    }

    #[test]
    fn sys_path_directories_name_the_repository_root_as_the_empty_string() {
        let projects = projects_of(&[("pytest.ini", "[pytest]\n"), ("loose/test_y.py", "")]);

        let directories = sys_path_directories(&projects, "loose/test_y.py");

        assert_eq!(directories, vec!["loose".to_string(), String::new()]);
    }

    #[test]
    fn sys_path_directories_list_each_directory_once() {
        let projects = projects_of(&[
            ("pytest.ini", "[pytest]\n"),
            ("conftest.py", ""),
            ("tests/conftest.py", ""),
            ("tests/test_a.py", ""),
            ("tests/test_b.py", ""),
        ]);

        let directories = sys_path_directories(&projects, "tests/test_a.py");

        assert_eq!(directories, vec!["tests".to_string(), String::new()]);
    }

    #[test]
    fn sys_path_directories_add_the_directories_of_other_collected_files() {
        let projects = projects_of(&[
            ("pytest.ini", "[pytest]\n"),
            ("one/test_a.py", ""),
            ("two/test_b.py", ""),
        ]);

        let directories = sys_path_directories(&projects, "one/test_a.py");

        assert!(directories.contains(&"two".to_string()));
    }

    #[test]
    fn sys_path_directories_stop_at_the_first_directory_without_init() {
        let projects = projects_of(&[
            ("pytest.ini", "[pytest]\n"),
            ("pkg/__init__.py", ""),
            ("pkg/sub/__init__.py", ""),
            ("pkg/sub/test_x.py", ""),
        ]);

        let directories = sys_path_directories(&projects, "pkg/sub/test_x.py");

        assert_eq!(directories, vec![String::new()]);
    }

    #[test]
    fn sys_path_directories_are_the_same_in_append_mode() {
        let projects = projects_of(&[
            ("pytest.ini", "[pytest]\naddopts = --import-mode=append\n"),
            ("loose/test_y.py", ""),
        ]);

        let directories = sys_path_directories(&projects, "loose/test_y.py");

        assert_eq!(directories, vec!["loose".to_string(), String::new()]);
    }

    #[test]
    fn sys_path_directories_skip_directories_that_pytest_does_not_enter() {
        let projects = projects_of(&[
            ("pytest.ini", "[pytest]\n"),
            ("node_modules/pkg/test_n.py", ""),
            ("tests/test_z.py", ""),
        ]);

        let directories = sys_path_directories(&projects, "tests/test_z.py");

        assert_eq!(directories, vec!["tests".to_string(), String::new()]);
    }

    #[test]
    fn sys_path_directories_in_importlib_mode_are_only_the_run_directory() {
        let projects = projects_of(&[
            (
                "pytest.ini",
                "[pytest]\naddopts = --import-mode=importlib\n",
            ),
            ("tests/conftest.py", ""),
            ("other/test_o.py", ""),
            ("tests/test_a.py", ""),
        ]);

        let directories = sys_path_directories(&projects, "tests/test_a.py");

        assert_eq!(directories, vec![String::new()]);
    }

    #[test]
    fn sys_path_directories_resolve_pythonpath_against_the_config_directory() {
        let projects = projects_of(&[
            ("proj/pytest.ini", "[pytest]\npythonpath = src ../shared\n"),
            ("proj/tests/test_x.py", ""),
        ]);

        let directories = sys_path_directories(&projects, "proj/tests/test_x.py");

        assert_eq!(
            directories,
            vec![
                "proj/tests".to_string(),
                String::new(),
                "proj".to_string(),
                "proj/src".to_string(),
                "shared".to_string(),
            ]
        );
    }

    #[test]
    fn sys_path_directories_drop_pythonpath_entries_outside_the_repository() {
        let projects = projects_of(&[("pytest.ini", "[pytest]\npythonpath = ../outside .\n")]);

        let directories = sys_path_directories(&projects, "test_x.py");

        assert_eq!(directories, vec![String::new()]);
    }

    #[test]
    fn sys_path_directories_in_importlib_mode_add_pythonpath_after_the_run_directory() {
        let projects = projects_of(&[(
            "pytest.ini",
            "[pytest]\naddopts = --import-mode=importlib\npythonpath = src\n",
        )]);

        let directories = sys_path_directories(&projects, "tests/test_x.py");

        assert_eq!(directories, vec![String::new(), "src".to_string()]);
    }

    fn lookup_for(files: &[(&str, &str)]) -> SysPathLookup {
        let mut fs = MemoryFs::new();
        for (path, content) in files {
            fs.add_file(&format!("/repo/{path}"), content);
        }
        let tracked: Vec<&str> = files.iter().map(|(path, _)| *path).collect();
        sys_path_lookup(Path::new("/repo"), &tracked, &fs, &mut ReducerCache::new())
    }

    fn shared_group_count(first: PythonRootSet, second: PythonRootSet) -> usize {
        let second = second.into_groups();
        first
            .into_groups()
            .iter()
            .filter(|group| second.iter().any(|other| Rc::ptr_eq(group, other)))
            .count()
    }

    #[test]
    fn sys_path_lookup_gives_two_files_of_one_session_the_same_session_group() {
        let lookup = lookup_for(&[
            ("pytest.ini", "[pytest]\ntestpaths = tests\n"),
            ("tests/one/test_a.py", ""),
            ("tests/two/test_b.py", ""),
        ]);

        let shared =
            shared_group_count(lookup("tests/one/test_a.py"), lookup("tests/two/test_b.py"));

        assert_eq!(shared, 1);
    }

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
