//! The `soll affected pytest` projection: the test files to run for each pytest project.

use std::collections::BTreeMap;

use serde::Serialize;
use soll_core::FileId;
use soll_graph::affected::AffectedSet;
use soll_graph::types::FileNode;

use super::{ancestors, parent, PYTEST_CONFIG_PARSED, PYTEST_TEST};
use crate::traits::ProjectionContext;

const PYTHON_SUFFIX: &str = ".py";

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
    test_files: Vec<String>,
    reasons: Vec<RunAllReason>,
}

impl From<(String, Selection)> for Project {
    fn from((rootdir, mut selection): (String, Selection)) -> Self {
        selection.test_files.sort_unstable();
        Self {
            rootdir,
            config: selection.config,
            run_all: !selection.reasons.is_empty(),
            test_files: selection.test_files,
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
    for path in deleted_python_files(ctx) {
        add_deleted_file(&mut selections, path);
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
    let Some(rootdir) = node.annotations.get(&PYTEST_TEST) else {
        return;
    };
    let test_file = below(node.path.as_str(), &rootdir).to_string();
    let selection = selections.entry(rootdir).or_default();
    if affected.is_affected(node.file_id) {
        selection.test_files.push(test_file);
    }
}

fn add_deleted_file(selections: &mut Selections, path: &str) {
    let rootdir = ancestors(parent(path))
        .find(|directory| selections.contains_key(*directory))
        .unwrap_or_default()
        .to_string();
    let selection = selections.entry(rootdir).or_default();
    selection.reasons.push(RunAllReason::DeletedFile {
        path: path.to_string(),
    });
}

fn deleted_python_files<'c>(ctx: &'c ProjectionContext<'_>) -> Vec<&'c str> {
    let mut deleted: Vec<&str> = ctx
        .changed_paths
        .iter()
        .map(String::as_str)
        .filter(|path| path.ends_with(PYTHON_SUFFIX))
        .filter(|path| !has_node(ctx, path))
        .collect();
    deleted.sort_unstable();
    deleted.dedup();
    deleted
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
