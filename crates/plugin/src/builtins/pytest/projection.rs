//! The `soll affected pytest` projection: the test files to run for each pytest project.
//!
//! One entry is one pytest run with one config. `args` has the arguments of that run for the
//! repository root as the working directory. It names the config, the rootdir and the confcutdir,
//! because pytest takes them from the config that is nearest to a test file argument.

use std::collections::BTreeMap;

use serde::Serialize;
use soll_core::FileId;
use soll_graph::affected::AffectedSet;
use soll_graph::types::FileNode;

use super::{parent, PYTEST_CONFIG_PARSED, PYTEST_TEST};
use crate::traits::ProjectionContext;

const CONFIG_OPTION: &str = "-c";
const ROOTDIR_OPTION: &str = "--rootdir";
const CONFCUTDIR_OPTION: &str = "--confcutdir";
const REPOSITORY_ROOT_ARGUMENT: &str = ".";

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
    fn from((rootdir, mut selection): (String, Selection)) -> Self {
        selection.affected_tests.sort_unstable();
        let run_all = !selection.reasons.is_empty();
        let rootdir_argument = if rootdir.is_empty() {
            REPOSITORY_ROOT_ARGUMENT.to_string()
        } else {
            rootdir.clone()
        };

        let mut args = Vec::new();
        if let Some(config) = &selection.config {
            args.extend([CONFIG_OPTION.to_string(), config.clone()]);
        }
        args.extend([
            ROOTDIR_OPTION.to_string(),
            rootdir_argument.clone(),
            CONFCUTDIR_OPTION.to_string(),
            rootdir_argument.clone(),
        ]);
        if !run_all {
            args.extend(selection.affected_tests.iter().cloned());
        } else if !rootdir.is_empty() {
            args.push(rootdir.clone());
        }

        Self {
            test_files: selection
                .affected_tests
                .iter()
                .map(|path| below(path, &rootdir).to_string())
                .collect(),
            rootdir: rootdir_argument,
            config: selection.config,
            run_all,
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

fn below<'p>(path: &'p str, directory: &str) -> &'p str {
    path.strip_prefix(directory)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(path)
}
