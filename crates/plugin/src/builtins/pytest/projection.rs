//! The `soll affected pytest` projection: the test files to run for each pytest project.
//!
//! One entry is one pytest run with one config. `args` has the arguments of that run for `cwd` as
//! the working directory. It names the config and the rootdir, because pytest takes them from the
//! config that is nearest to a test file argument. An entry with a config keeps the confcutdir of
//! the full run: the addopts value, else the directory of the config. An entry without a config
//! sets the confcutdir to `cwd`. The selected files get each test file that assigns
//! `pytest_plugins`, and `args` names each session conftest.py outside their directory chain.
//! The narrowed run then loads the same conftest files and plugins as the full run.
//! `args` lists the test files in the collection order of the full run, because a plugin acts only
//! on the tests that pytest collects after the module that declares it. A path argument loads a
//! conftest.py at startup. An entry runs all tests when that changes the result of the full run.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use soll_core::FileId;
use soll_graph::affected::AffectedSet;
use soll_graph::types::FileNode;

use super::manifest::is_python_manifest;
use super::{
    ancestors, parent, PYTEST_COLLECTION_ROOTS, PYTEST_CONFIG_PARSED, PYTEST_DECLARES_PLUGINS,
    PYTEST_NESTED_CONFTEST, PYTEST_SESSION_CONFTEST, PYTEST_STARTUP_HOOKS, PYTEST_TEST,
};
use crate::traits::ProjectionContext;

const CONFIG_OPTION: &str = "-c";
const EMPTY_CONFIG: &str = "/dev/null";
const ROOTDIR_OPTION: &str = "--rootdir";
const CONFCUTDIR_OPTION: &str = "--confcutdir";
const WORKING_DIRECTORY: &str = ".";
const PARENT_DIRECTORY: &str = "..";
const ADDOPTION_HOOK: &str = "pytest_addoption";
const CONFIGURE_HOOK: &str = "pytest_configure";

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
    PluginsInNestedConftest { path: String },
    HookInNestedConftest { path: String, hook: String },
}

struct NestedConftest {
    path: String,
    declares_plugins: bool,
    startup_hooks: Vec<String>,
}

impl NestedConftest {
    fn hook_acts_early_on_the_chain(&self, hook: &str, tests: &[String]) -> bool {
        match hook {
            ADDOPTION_HOOK => true,
            CONFIGURE_HOOK => self.has_a_test_outside_its_directory(tests),
            _ => false,
        }
    }

    fn has_a_test_outside_its_directory(&self, tests: &[String]) -> bool {
        let directory = parent(&self.path);
        tests.iter().any(|test| !is_at_or_below(test, directory))
    }
}

#[derive(Default)]
struct Selection {
    config: Option<String>,
    affected_tests: Vec<String>,
    plugin_declarations: Vec<String>,
    session_conftests: BTreeSet<String>,
    collection_roots: Vec<String>,
    nested_conftests: Vec<NestedConftest>,
    reasons: Vec<RunAllReason>,
}

impl Selection {
    fn tests_to_run(&self) -> Vec<String> {
        let mut tests = self.affected_tests.clone();
        if !tests.is_empty() {
            tests.extend(self.plugin_declarations.iter().cloned());
        }
        tests.sort_by(|left, right| {
            self.collection_order_of(left)
                .cmp(&self.collection_order_of(right))
        });
        tests.dedup();
        tests
    }

    fn collection_order_of<'p>(&self, path: &'p str) -> (usize, Vec<&'p str>) {
        let root_index = self
            .collection_roots
            .iter()
            .position(|root| is_at_or_below(path, root))
            .unwrap_or(self.collection_roots.len());
        (root_index, path.split('/').collect())
    }

    fn nested_conftest_reasons(&self, tests: &[String]) -> Vec<RunAllReason> {
        let outside_the_chain = self.conftests_outside_the_chain_of(tests);
        let mut reasons = Vec::new();
        for conftest in &self.nested_conftests {
            if conftest.declares_plugins {
                reasons.push(RunAllReason::PluginsInNestedConftest {
                    path: conftest.path.clone(),
                });
            }
            let is_outside_the_chain = outside_the_chain.contains(&conftest.path);
            reasons.extend(
                conftest
                    .startup_hooks
                    .iter()
                    .filter(|hook| {
                        is_outside_the_chain || conftest.hook_acts_early_on_the_chain(hook, tests)
                    })
                    .map(|hook| RunAllReason::HookInNestedConftest {
                        path: conftest.path.clone(),
                        hook: hook.clone(),
                    }),
            );
        }
        reasons
    }

    fn conftests_outside_the_chain_of(&self, tests: &[String]) -> Vec<String> {
        if tests.is_empty() {
            return Vec::new();
        }
        let chain: BTreeSet<&str> = tests
            .iter()
            .flat_map(|test| ancestors(parent(test)))
            .collect();
        self.session_conftests
            .iter()
            .filter(|conftest| !chain.contains(parent(conftest)))
            .cloned()
            .collect()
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
    fn from((rootdir, mut selection): (String, Selection)) -> Self {
        let tests = selection.tests_to_run();
        let nested_conftest_reasons = selection.nested_conftest_reasons(&tests);
        selection.reasons.extend(nested_conftest_reasons);
        let run_all = !selection.reasons.is_empty();
        let test_files: Vec<String> = tests
            .iter()
            .map(|path| relative_to(path, &rootdir))
            .collect();

        let mut args = selection.settings_args(&rootdir);
        if !run_all {
            args.extend(test_files.iter().cloned());
            args.extend(
                selection
                    .conftests_outside_the_chain_of(&tests)
                    .iter()
                    .map(|conftest| relative_to(conftest, &rootdir)),
            );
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
    for node in ctx.graph.nodes() {
        add_governing_config(&mut selections, node);
        add_test_file(&mut selections, node, affected);
        add_session_conftest(&mut selections, node);
        add_nested_conftest(&mut selections, node);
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
    selection.collection_roots = node
        .annotations
        .get(&PYTEST_COLLECTION_ROOTS)
        .unwrap_or_default();
    if !parsed {
        selection.reasons.push(RunAllReason::UnparsedConfig {
            path: path.to_string(),
        });
    }
}

fn add_test_file(selections: &mut Selections, node: &FileNode, affected: &AffectedSet) {
    let rootdirs = node.annotations.get(&PYTEST_TEST).unwrap_or_default();
    let declares_plugins = node
        .annotations
        .get(&PYTEST_DECLARES_PLUGINS)
        .unwrap_or_default();
    let path = node.path.as_str();
    for rootdir in rootdirs {
        let selection = selections.entry(rootdir).or_default();
        if affected.is_affected(node.file_id) {
            selection.affected_tests.push(path.to_string());
        }
        if declares_plugins {
            selection.plugin_declarations.push(path.to_string());
        }
    }
}

fn add_session_conftest(selections: &mut Selections, node: &FileNode) {
    let rootdirs = node
        .annotations
        .get(&PYTEST_SESSION_CONFTEST)
        .unwrap_or_default();
    for rootdir in rootdirs {
        selections
            .entry(rootdir)
            .or_default()
            .session_conftests
            .insert(node.path.as_str().to_string());
    }
}

fn add_nested_conftest(selections: &mut Selections, node: &FileNode) {
    let rootdirs = node
        .annotations
        .get(&PYTEST_NESTED_CONFTEST)
        .unwrap_or_default();
    for rootdir in rootdirs {
        selections
            .entry(rootdir)
            .or_default()
            .nested_conftests
            .push(NestedConftest {
                path: node.path.as_str().to_string(),
                declares_plugins: node
                    .annotations
                    .get(&PYTEST_DECLARES_PLUGINS)
                    .unwrap_or_default(),
                startup_hooks: node
                    .annotations
                    .get(&PYTEST_STARTUP_HOOKS)
                    .unwrap_or_default(),
            });
    }
}

fn rootdirs_that_a_manifest_can_affect(selections: &Selections, manifest: &str) -> Vec<String> {
    let directory = parent(manifest);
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
