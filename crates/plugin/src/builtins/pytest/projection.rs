//! The `soll affected pytest` projection: the test files to run for each pytest project.
//!
//! One entry is one pytest run with one config. `args` has the arguments of that run for `cwd` as
//! the working directory. It names the config and the rootdir, because pytest takes them from the
//! config that is nearest to a test file argument. An entry with a config keeps the confcutdir of
//! the full run: the addopts value, else the directory of the config. An entry without a config
//! sets the confcutdir to `cwd`. `args` has no path argument, so pytest collects like the full run
//! and loads the same conftest files, plugins and test modules at the same time and in the same
//! order. `args` deselects each test file of the run that is not selected, by its node id.
//! pytest gives a test file outside the rootdir a node id relative to its initial path, so two files
//! can share a node id. `args` deselects a node id only when no file with that node id is selected.
//! After pytest's deselect step, each difference to the full run sets `runAll`: a hook that sees
//! the item list, a test file outside the rootdir without a known node id, a `pytest11` entry
//! point of the environment, a config whose `addopts` enable pytest-mypy, and a doctest file
//! with a suffix whose examples soll does not read.
//! A changed file that can declare `pytest11` entry points has the reach of an installed plugin.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;
use soll_core::FileId;
use soll_graph::affected::AffectedSet;
use soll_graph::types::FileNode;

use super::manifest::is_python_manifest;
use super::manifest::REQUIREMENTS_DIRECTORY;
use super::{
    ancestors, parent, PYTEST_AFTER_DESELECT_HOOK, PYTEST_CHANGED_ENTRY_POINTS,
    PYTEST_CHECKER_PLUGIN, PYTEST_CONFIG_PARSED, PYTEST_NODE_ID_OUTSIDE_ROOTDIR,
    PYTEST_SESSION_CONFTEST, PYTEST_TEST, PYTEST_UNREAD_DOCTEST_FILE, PYTEST_UNREAD_ENTRY_POINTS,
};
use crate::traits::ProjectionContext;

const CONFIG_OPTION: &str = "-c";
const EMPTY_CONFIG: &str = "/dev/null";
const ROOTDIR_OPTION: &str = "--rootdir";
const CONFCUTDIR_OPTION: &str = "--confcutdir";
const WORKING_DIRECTORY: &str = ".";
const PARENT_DIRECTORY: &str = "..";
const DESELECT_OPTION: &str = "--deselect";
const ALL_ITEMS_OF_A_FILE: &str = "::";
const CONFTEST: &str = "conftest.py";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AffectedTests {
    run_all: bool,
    projects: Vec<Project>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Project {
    rootdir: String,
    config: Option<String>,
    cwd: String,
    run_all: bool,
    test_files: Vec<String>,
    args: Vec<String>,
    reasons: Vec<RunAllReason>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum RunAllReason {
    UnparsedConfig { path: String },
    DeletedFile { path: String },
    ManifestChanged { path: String },
    UnreadEntryPoints { path: String },
    EntryPointsChanged { path: String },
    AfterDeselectHook { path: String },
    TestFilesOutsideRootdir { path: String },
    CheckerPlugin { option: String },
    DoctestFileUnread { path: String },
}

#[derive(Default)]
struct Selection {
    config: Option<String>,
    node_ids: BTreeMap<String, Option<String>>,
    affected_tests: BTreeSet<String>,
    reasons: Vec<RunAllReason>,
}

impl Selection {
    fn deselected_node_ids(&self) -> Vec<&str> {
        let mut has_a_selected_file: BTreeMap<&str, bool> = BTreeMap::new();
        for (path, node_id) in &self.node_ids {
            if let Some(node_id) = node_id {
                *has_a_selected_file.entry(node_id).or_default() |=
                    self.affected_tests.contains(path);
            }
        }
        has_a_selected_file
            .into_iter()
            .filter(|(_, selected)| !selected)
            .map(|(node_id, _)| node_id)
            .collect()
    }

    fn first_test_file_without_a_node_id(&self) -> Option<&String> {
        self.node_ids
            .iter()
            .find(|(_, node_id)| node_id.is_none())
            .map(|(path, _)| path)
    }

    fn settings_args(&self, rootdir: &str) -> Vec<String> {
        match &self.config {
            Some(config) => vec![
                CONFIG_OPTION.to_string(),
                relative_to(config, rootdir),
                ROOTDIR_OPTION.to_string(),
                WORKING_DIRECTORY.to_string(),
            ],
            None => [
                CONFIG_OPTION,
                EMPTY_CONFIG,
                ROOTDIR_OPTION,
                WORKING_DIRECTORY,
                CONFCUTDIR_OPTION,
                WORKING_DIRECTORY,
            ]
            .map(str::to_string)
            .to_vec(),
        }
    }
}

impl From<(String, Selection)> for Project {
    fn from((rootdir, selection): (String, Selection)) -> Self {
        let run_all = !selection.reasons.is_empty();
        let test_files: Vec<String> = selection
            .affected_tests
            .iter()
            .map(|path| relative_to(path, &rootdir))
            .collect();

        let mut args = selection.settings_args(&rootdir);
        if !run_all && !test_files.is_empty() {
            for node_id in selection.deselected_node_ids() {
                args.push(DESELECT_OPTION.to_string());
                args.push(format!("{node_id}{ALL_ITEMS_OF_A_FILE}"));
            }
        }

        let cwd = if rootdir.is_empty() {
            WORKING_DIRECTORY.to_string()
        } else {
            rootdir
        };
        Self {
            rootdir: cwd.clone(),
            config: selection.config,
            cwd,
            run_all,
            test_files,
            args,
            reasons: selection.reasons,
        }
    }
}

type Selections = BTreeMap<String, Selection>;

pub(super) fn affected_tests(
    ctx: &ProjectionContext<'_>,
) -> Option<Box<dyn erased_serde::Serialize>> {
    let affected = ctx.affected?;
    let mut selections = Selections::new();
    let mut unread_entry_points: Vec<&str> = Vec::new();
    let mut changed_entry_points: Vec<&str> = Vec::new();
    let mut after_deselect_hooks: Vec<&FileNode> = Vec::new();
    for node in ctx.graph.nodes_by_path() {
        add_governing_config(&mut selections, node);
        add_test_file(&mut selections, node, affected);
        if node.annotations.has(&PYTEST_UNREAD_ENTRY_POINTS) {
            unread_entry_points.push(node.path.as_str());
        }
        if node.annotations.has(&PYTEST_CHANGED_ENTRY_POINTS) {
            changed_entry_points.push(node.path.as_str());
        }
        if node.annotations.has(&PYTEST_AFTER_DESELECT_HOOK) {
            after_deselect_hooks.push(node);
        }
    }
    unread_entry_points.sort_unstable();
    for path in unread_entry_points {
        for selection in selections.values_mut() {
            selection.reasons.push(RunAllReason::UnreadEntryPoints {
                path: path.to_string(),
            });
        }
    }
    changed_entry_points.sort_unstable();
    for path in changed_entry_points {
        for selection in selections.values_mut() {
            selection.reasons.push(RunAllReason::EntryPointsChanged {
                path: path.to_string(),
            });
        }
    }
    after_deselect_hooks.sort_unstable_by_key(|node| node.path.as_str());
    for node in after_deselect_hooks {
        for rootdir in rootdirs_that_can_load(&selections, node) {
            if let Some(selection) = selections.get_mut(&rootdir) {
                selection.reasons.push(RunAllReason::AfterDeselectHook {
                    path: node.path.as_str().to_string(),
                });
            }
        }
    }
    for path in changed_manifests_with_a_node(ctx) {
        for rootdir in rootdirs_that_a_manifest_can_affect(&selections, path) {
            if let Some(selection) = selections.get_mut(&rootdir) {
                selection.reasons.push(RunAllReason::ManifestChanged {
                    path: path.to_string(),
                });
            }
        }
    }
    for path in changed_paths_without_a_node(ctx) {
        for selection in selections.values_mut() {
            selection.reasons.push(RunAllReason::DeletedFile {
                path: path.to_string(),
            });
        }
    }
    for selection in selections.values_mut() {
        if let Some(path) = selection.first_test_file_without_a_node_id().cloned() {
            selection
                .reasons
                .push(RunAllReason::TestFilesOutsideRootdir { path });
        }
    }
    let projects: Vec<Project> = selections.into_iter().map(Project::from).collect();
    Some(Box::new(AffectedTests {
        run_all: projects.iter().any(|project| project.run_all),
        projects,
    }))
}

fn add_governing_config(selections: &mut Selections, node: &FileNode) {
    let Some(parsed) = node.annotations.get(&PYTEST_CONFIG_PARSED) else {
        return;
    };
    let path = node.path.as_str();
    let selection = selections.entry(parent(path).to_string()).or_default();
    selection.config = Some(path.to_string());
    if !parsed {
        selection.reasons.push(RunAllReason::UnparsedConfig {
            path: path.to_string(),
        });
    }
    if let Some(option) = node.annotations.get(&PYTEST_CHECKER_PLUGIN) {
        selection
            .reasons
            .push(RunAllReason::CheckerPlugin { option });
    }
}

fn add_test_file(selections: &mut Selections, node: &FileNode, affected: &AffectedSet) {
    let rootdirs = node.annotations.get(&PYTEST_TEST).unwrap_or_default();
    let node_ids_outside = node
        .annotations
        .get(&PYTEST_NODE_ID_OUTSIDE_ROOTDIR)
        .unwrap_or_default();
    let path = node.path.as_str();
    let unread_doctest_file = node.annotations.has(&PYTEST_UNREAD_DOCTEST_FILE);
    for rootdir in rootdirs {
        let node_id = node_id(path, &rootdir, &node_ids_outside);
        let selection = selections.entry(rootdir).or_default();
        if unread_doctest_file {
            selection.reasons.push(RunAllReason::DoctestFileUnread {
                path: path.to_string(),
            });
        }
        selection.node_ids.insert(path.to_string(), node_id);
        if affected.is_affected(node.file_id) {
            selection.affected_tests.insert(path.to_string());
        }
    }
}

fn node_id(
    path: &str,
    rootdir: &str,
    node_ids_outside: &HashMap<String, String>,
) -> Option<String> {
    let relative = relative_to(path, rootdir);
    if relative.starts_with(PARENT_DIRECTORY) {
        node_ids_outside.get(rootdir).cloned()
    } else {
        Some(relative)
    }
}

fn rootdirs_that_can_load(selections: &Selections, node: &FileNode) -> Vec<String> {
    let path = node.path.as_str();
    if path.rsplit('/').next() != Some(CONFTEST) {
        return selections.keys().cloned().collect();
    }
    let directory = parent(path);
    let session_rootdirs = node
        .annotations
        .get(&PYTEST_SESSION_CONFTEST)
        .unwrap_or_default();
    selections
        .keys()
        .filter(|rootdir| {
            is_at_or_below(rootdir, directory)
                || is_at_or_below(directory, rootdir)
                || session_rootdirs.contains(rootdir)
        })
        .cloned()
        .collect()
}

fn rootdirs_that_a_manifest_can_affect(selections: &Selections, manifest: &str) -> Vec<String> {
    let directory = scope_directory(manifest);
    let governing = ancestors(directory).find(|rootdir| selections.contains_key(*rootdir));
    let rootdirs: Vec<String> = selections
        .keys()
        .filter(|rootdir| is_at_or_below(rootdir, directory) || Some(rootdir.as_str()) == governing)
        .cloned()
        .collect();
    if rootdirs.is_empty() {
        selections.keys().cloned().collect()
    } else {
        rootdirs
    }
}

fn scope_directory(manifest: &str) -> &str {
    ancestors(parent(manifest))
        .filter(|directory| directory.rsplit('/').next() == Some(REQUIREMENTS_DIRECTORY))
        .last()
        .map_or(parent(manifest), parent)
}

fn is_at_or_below(path: &str, directory: &str) -> bool {
    directory.is_empty()
        || path == directory
        || path
            .strip_prefix(directory)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn changed_manifests_with_a_node<'c>(ctx: &'c ProjectionContext<'_>) -> Vec<&'c str> {
    let mut paths: Vec<&str> = ctx
        .changed_paths
        .iter()
        .map(String::as_str)
        .filter(|path| is_python_manifest(path) && has_node(ctx, path))
        .collect();
    paths.sort_unstable();
    paths.dedup();
    paths
}

fn changed_paths_without_a_node<'c>(ctx: &'c ProjectionContext<'_>) -> Vec<&'c str> {
    let mut paths: Vec<&str> = ctx
        .changed_paths
        .iter()
        .map(String::as_str)
        .filter(|path| !has_node(ctx, path))
        .collect();
    paths.sort_unstable();
    paths.dedup();
    paths
}

fn has_node(ctx: &ProjectionContext<'_>, path: &str) -> bool {
    ctx.interner
        .lookup(path)
        .is_some_and(|id| ctx.graph.node(FileId::new(id)).is_some())
}

fn relative_to(path: &str, directory: &str) -> String {
    let directories: Vec<&str> = directory
        .split('/')
        .filter(|name| !name.is_empty())
        .collect();
    let names: Vec<&str> = path.split('/').collect();
    let shared = directories
        .iter()
        .zip(&names)
        .take_while(|(directory, name)| directory == name)
        .count();
    let upward = std::iter::repeat_n(PARENT_DIRECTORY, directories.len() - shared);
    upward
        .chain(names[shared..].iter().copied())
        .collect::<Vec<&str>>()
        .join("/")
}
