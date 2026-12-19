//! The `soll affected pytest` projection: the test files to run for each pytest project.
//!
//! One entry is one pytest run with one config. `args` has the arguments of that run for `cwd` as
//! the working directory. It names the config, the rootdir and the confcutdir, because pytest
//! takes them from the config that is nearest to a test file argument.

use std::collections::BTreeMap;

use serde::Serialize;
use soll_core::FileId;
use soll_graph::affected::AffectedSet;
use soll_graph::types::FileNode;

use super::{parent, PYTEST_CONFIG_PARSED, PYTEST_TEST};
use crate::traits::ProjectionContext;

const CONFIG_OPTION: &str = "-c";
const EMPTY_CONFIG: &str = "/dev/null";
const ROOTDIR_OPTION: &str = "--rootdir";
const CONFCUTDIR_OPTION: &str = "--confcutdir";
const WORKING_DIRECTORY: &str = ".";
const PARENT_DIRECTORY: &str = "..";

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
}

#[derive(Default)]
struct Selection {
    config: Option<String>,
    affected_tests: Vec<String>,
    reasons: Vec<RunAllReason>,
}

impl From<(String, Selection)> for Project {
    fn from((rootdir, selection): (String, Selection)) -> Self {
        let run_all = !selection.reasons.is_empty();
        let mut test_files: Vec<String> = selection
            .affected_tests
            .iter()
            .map(|path| relative_to(path, &rootdir))
            .collect();
        test_files.sort_unstable();

        let config_argument = match &selection.config {
            Some(config) => relative_to(config, &rootdir),
            None => EMPTY_CONFIG.to_string(),
        };
        let mut args: Vec<String> = [
            CONFIG_OPTION,
            &config_argument,
            ROOTDIR_OPTION,
            WORKING_DIRECTORY,
            CONFCUTDIR_OPTION,
            WORKING_DIRECTORY,
        ]
        .map(str::to_string)
        .to_vec();
        if !run_all {
            args.extend(test_files.iter().cloned());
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
    if !parsed {
        selection.reasons.push(RunAllReason::UnparsedConfig {
            path: path.to_string(),
        });
    }
}

fn add_test_file(selections: &mut Selections, node: &FileNode, affected: &AffectedSet) {
    let rootdirs = node.annotations.get(&PYTEST_TEST).unwrap_or_default();
    for rootdir in rootdirs {
        let selection = selections.entry(rootdir).or_default();
        if affected.is_affected(node.file_id) {
            selection
                .affected_tests
                .push(node.path.as_str().to_string());
        }
    }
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
