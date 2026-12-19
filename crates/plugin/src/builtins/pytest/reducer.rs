//! GraphReducer for the files that pytest loads without an import statement.

use std::collections::BTreeSet;

use soll_core::annotations::Annotations;
use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::{FileId, RootRelativePath};
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge, FileNode};
use soll_parser::python::PYTHON_SESSION_PLUGINS;
use soll_pytest_config::PytestProjects;
use soll_resolver::python::{PythonResolution, PythonResolver};
use soll_resolver::python_index::{PythonModuleIndex, PythonRoots};

use super::{ancestors, parent, sys_path_of, PYTEST_CONFIG_PARSED, PYTEST_TEST};

const PYTHON_SUFFIX: &str = ".py";
const CONFTEST: &str = "conftest.py";
const PACKAGE_INIT: &str = "__init__.py";
const NO_IMPORTER: &str = "";

/// Adds one edge from each pytest test file to each conftest.py, config file, plugin module and
/// plugin declaration of its session, and marks the test file with the rootdir of its project.
/// pytest imports a test file and a conftest.py by path, so each also gets its package `__init__.py` files.
#[derive(Debug)]
pub(super) struct PytestReducer;

impl GraphReducer for PytestReducer {
    fn name(&self) -> &str {
        "Pytest"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let tracked = tracked_paths(ctx);
        if !tracked.iter().any(|path| path.ends_with(PYTHON_SUFFIX)) {
            return;
        }
        let projects = PytestProjects::discover(ctx.vfs, ctx.root, &tracked);
        report_config_problems(ctx, &projects);
        mark_governing_configs(ctx, &projects);

        let mut loaded_for_each_test = plugin_module_files(ctx, &projects, &tracked);
        loaded_for_each_test.extend(test_files_that_declare_plugins(ctx, &projects));

        for path in &tracked {
            let rootdir = rootdir_of_test(&projects, path);
            if rootdir.is_none() && !is_conftest(path) {
                continue;
            }
            let mut loaded: BTreeSet<String> = package_init_files(&tracked, path).collect();
            if rootdir.is_some() {
                loaded.extend(projects.session_conftests(path));
                loaded.extend(projects.config_files(path));
                loaded.extend(loaded_for_each_test.iter().cloned());
            }
            loaded.remove(path);

            let from = node_of(ctx, path);
            if let (Some(rootdir), Some(node)) = (&rootdir, ctx.graph.node_mut(from)) {
                node.annotations.set(&PYTEST_TEST, rootdir);
            }
            for target in &loaded {
                let to = node_of(ctx, target);
                ctx.graph.add_edge(FileEdge {
                    from,
                    to,
                    kind: EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                    raw_specifier: None,
                });
            }
        }
    }
}

fn is_conftest(path: &str) -> bool {
    path.rsplit('/').next() == Some(CONFTEST)
}

fn package_init_files<'t>(
    tracked: &'t [String],
    path: &'t str,
) -> impl Iterator<Item = String> + 't {
    ancestors(parent(path))
        .take_while(|directory| !directory.is_empty())
        .map(|directory| format!("{directory}/{PACKAGE_INIT}"))
        .take_while(|init| tracked.binary_search(init).is_ok())
}

fn tracked_paths(ctx: &ReducerContext<'_>) -> Vec<String> {
    let mut tracked: Vec<String> = match ctx.file_set {
        Some(files) => files.iter().cloned().collect(),
        None => ctx
            .graph
            .nodes()
            .map(|node| node.path.as_str().to_owned())
            .collect(),
    };
    tracked.sort_unstable();
    tracked
}

fn rootdir_of_test(projects: &PytestProjects, path: &str) -> Option<String> {
    if !projects.is_test_file(path) {
        return None;
    }
    match projects.config_for(path) {
        Some(config) if !config.parsed => None,
        Some(config) => Some(config.dir.clone()),
        None => Some(String::new()),
    }
}

fn report_config_problems(ctx: &mut ReducerContext<'_>, projects: &PytestProjects) {
    for problem in projects.diagnostics() {
        ctx.diagnostics.push(
            Diagnostic::new(
                ErrorCode::WorkspaceDiscoveryFailed,
                format!("pytest configuration: {}", problem.reason),
            )
            .with_file(&problem.file),
        );
    }
}

fn mark_governing_configs(ctx: &mut ReducerContext<'_>, projects: &PytestProjects) {
    for config in projects.configs() {
        let governs = projects
            .config_for(&config.path)
            .is_some_and(|governing| governing.path == config.path);
        if !governs {
            continue;
        }
        let config_node = node_of(ctx, &config.path);
        if let Some(node) = ctx.graph.node_mut(config_node) {
            node.annotations.set(&PYTEST_CONFIG_PARSED, &config.parsed);
        }
    }
}

fn plugin_module_files(
    ctx: &mut ReducerContext<'_>,
    projects: &PytestProjects,
    tracked: &[String],
) -> Vec<String> {
    let plugins = projects.plugin_modules();
    if plugins.is_empty() {
        return Vec::new();
    }
    let index = PythonModuleIndex::build(tracked);
    let project_roots = PythonRoots::discover(ctx.root, tracked, ctx.vfs, &[] as &[&str]).roots;
    let mut files = Vec::new();
    for plugin in plugins {
        let mut roots = project_roots.clone();
        roots.extend(sys_path_of(projects, &plugin.declared_in));
        let resolver = PythonResolver::new(&index, &roots);
        match resolver.resolve(NO_IMPORTER, &plugin.module, &[]) {
            PythonResolution::Files(sources) => files.extend(sources),
            PythonResolution::Compiled {
                paths,
                files: sources,
            } => {
                files.extend(paths);
                files.extend(sources);
            }
            PythonResolution::External { .. } => {}
            PythonResolution::Unresolved {
                reason,
                files: sources,
                compiled,
            } => {
                files.extend(sources);
                files.extend(compiled);
                ctx.diagnostics.push(
                    Diagnostic::new(
                        ErrorCode::UnresolvedImport,
                        format!(
                            "cannot resolve the pytest plugin '{}' from '{}': {reason}",
                            plugin.module, plugin.declared_in
                        ),
                    )
                    .with_file(&plugin.declared_in),
                );
            }
        }
    }
    files
}

fn test_files_that_declare_plugins(
    ctx: &ReducerContext<'_>,
    projects: &PytestProjects,
) -> Vec<String> {
    let mut files: Vec<String> = ctx
        .facts
        .iter()
        .map(|(_file_id, fact)| fact)
        .filter(|fact| fact.annotations.has(&PYTHON_SESSION_PLUGINS))
        .map(|fact| fact.path.as_str())
        .filter(|path| projects.is_test_file(path))
        .map(str::to_string)
        .collect();
    files.sort_unstable();
    files
}

fn node_of(ctx: &mut ReducerContext<'_>, path: &str) -> FileId {
    let file_id = FileId::new(ctx.interner.intern(path));
    if ctx.graph.node(file_id).is_none() {
        ctx.graph.add_node(FileNode {
            file_id,
            path: RootRelativePath::new(path),
            annotations: Annotations::new(),
        });
    }
    file_id
}
