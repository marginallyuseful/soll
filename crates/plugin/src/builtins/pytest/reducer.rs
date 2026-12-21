//! GraphReducer for the files that pytest loads without an import statement.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use soll_core::annotations::Annotations;
use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::{FileId, RootRelativePath};
use soll_core::{LineColumn, Span};
use soll_facts::python::is_doctest_text;
use soll_facts::types::FileFact;
use soll_graph::reducer::builtins::python::followed_file;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge, FileNode};
use soll_parser::python::{PythonSiteKind, PYTHON_HOOKS, PYTHON_SESSION_PLUGINS, PYTHON_SITES};
use soll_pytest_config::{AddOpts, ConfigFile, PytestProjects, ScopeCache};
use soll_resolver::python::{PythonResolution, PythonResolver};
use soll_resolver::python_index::{PythonModuleIndex, PythonRoots};

use super::{
    ancestors, parent, sys_path_of, PLUGIN_DECLARATION_EDGE_KIND, PYTEST_AFTER_DESELECT_HOOK,
    PYTEST_CHECKER_PLUGIN, PYTEST_CONFIG_PARSED, PYTEST_ENTRY_POINT_REFERENCE,
    PYTEST_NODE_ID_OUTSIDE_ROOTDIR, PYTEST_SESSION_CONFTEST, PYTEST_TEST,
    PYTEST_UNREAD_DOCTEST_FILE, PYTEST_UNREAD_ENTRY_POINTS,
};

const PYTHON_SUFFIX: &str = ".py";
const CONFTEST: &str = "conftest.py";
const PACKAGE_INIT: &str = "__init__.py";
const NO_IMPORTER: &str = "";
const REPOSITORY_ROOT: &str = "";
const MYPY_CHECKER: &str = "mypy";
const MYPY_FLAG_OPTION: &str = "--mypy";
const MYPY_PLUGIN_MODULE: &str = "pytest_mypy";
const MYPY_PLUGIN_OPTION: &str = "-p pytest_mypy";
const AFTER_DESELECT_HOOKS: [&str; 6] = [
    "pytest_collection",
    "pytest_collection_finish",
    "pytest_collection_modifyitems",
    "pytest_deselected",
    "pytest_report_collectionfinish",
    "pytest_runtestloop",
];
const CONFIG_FILE_NAMES: [&str; 7] = [
    "pytest.toml",
    ".pytest.toml",
    "pytest.ini",
    ".pytest.ini",
    "pyproject.toml",
    "tox.ini",
    "setup.cfg",
];

/// Adds one edge from each pytest test file to each conftest.py, config file, plugin module and
/// plugin declaration of its session, and marks the test file with the rootdir of each run that collects it.
/// pytest imports a test file and a conftest.py by path, so each also gets its package `__init__.py` files.
#[derive(Debug)]
pub(super) struct PytestReducer;

impl GraphReducer for PytestReducer {
    fn name(&self) -> &str {
        "Pytest"
    }

    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        let tracked = tracked_paths(ctx);
        if !has_python_files(ctx, &tracked) {
            return;
        }
        let projects = super::take_projects(ctx.reducer_cache, ctx.vfs, ctx.root, &tracked);
        let governing = governing_configs(&projects);
        let outer_runs = outer_runs(ctx, &governing, &tracked);
        report_config_problems(ctx, &projects);
        report_untainted_sites(ctx);
        mark_unread_entry_points(ctx, &projects);
        mark_governing_configs(ctx, &governing);
        mark_after_deselect_hooks(ctx);

        let plugin_declarations = test_files_that_declare_plugins(ctx, &projects);
        let loaded_for_each_test = plugin_module_files(ctx, &projects, &tracked);
        let mut rootdirs_of_conftest: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let scoped = projects.with_scope_cache();

        for path in &tracked {
            let rootdirs = rootdirs_of_test(&projects, &scoped, &governing, &outer_runs, path);
            let is_test = !rootdirs.is_empty();
            if !is_test && !is_conftest(path) {
                continue;
            }
            let mut loaded: BTreeSet<String> = package_init_files(&tracked, path).collect();
            if is_test {
                let session_conftests = scoped.session_conftests(path);
                for conftest in &session_conftests {
                    rootdirs_of_conftest
                        .entry(conftest.clone())
                        .or_default()
                        .extend(rootdirs.iter().cloned());
                }
                loaded.extend(session_conftests);
                loaded.extend(scoped.config_files(path));
                loaded.extend(loaded_for_each_test.iter().cloned());
            }
            loaded.remove(path);
            let declared: Vec<&String> = plugin_declarations
                .iter()
                .filter(|declaring| is_test && declaring.as_str() != path.as_str())
                .filter(|declaring| !loaded.contains(*declaring))
                .collect();

            let from = node_of(ctx, path);
            if let (true, Some(node)) = (is_test, ctx.graph.node_mut(from)) {
                node.annotations.set(&PYTEST_TEST, &rootdirs);
                if projects.is_unread_doctest_file(path) {
                    node.annotations.set(&PYTEST_UNREAD_DOCTEST_FILE, &true);
                }
                let node_ids = node_ids_outside_rootdirs(&projects, &rootdirs, path);
                if !node_ids.is_empty() {
                    node.annotations
                        .set_map(&PYTEST_NODE_ID_OUTSIDE_ROOTDIR, &node_ids);
                }
            }
            for target in &loaded {
                add_load_edge(ctx, from, target, EdgeKind::Resolved);
            }
            for target in declared {
                add_load_edge(ctx, from, target, PLUGIN_DECLARATION_EDGE_KIND);
            }
        }
        mark_session_conftests(ctx, rootdirs_of_conftest);
    }
}

fn add_load_edge(ctx: &mut ReducerContext<'_>, from: FileId, target: &str, kind: EdgeKind) {
    let to = node_of(ctx, target);
    ctx.graph.add_edge(FileEdge {
        from,
        to,
        kind,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });
}

fn mark_session_conftests(
    ctx: &mut ReducerContext<'_>,
    rootdirs_of_conftest: BTreeMap<String, BTreeSet<String>>,
) {
    for (conftest, rootdirs) in rootdirs_of_conftest {
        let rootdirs: Vec<String> = rootdirs.into_iter().collect();
        let conftest_node = node_of(ctx, &conftest);
        if let Some(node) = ctx.graph.node_mut(conftest_node) {
            node.annotations.set(&PYTEST_SESSION_CONFTEST, &rootdirs);
        }
    }
}

struct OuterRun {
    rootdir: String,
    without_nested_configs: PytestProjects,
}

impl OuterRun {
    fn collects(&self, path: &str) -> bool {
        below(path, &self.rootdir)
            .is_some_and(|path| self.without_nested_configs.is_test_file(path))
    }
}

fn is_conftest(path: &str) -> bool {
    file_name(path) == CONFTEST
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

fn has_python_files(ctx: &ReducerContext<'_>, tracked: &[String]) -> bool {
    tracked.iter().any(|path| path.ends_with(PYTHON_SUFFIX))
        || ctx
            .facts
            .iter()
            .any(|(_file_id, fact)| is_doctest_text(fact.path.as_str()))
}

fn tracked_paths(ctx: &ReducerContext<'_>) -> Vec<String> {
    #[allow(clippy::disallowed_methods)]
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

fn governing_configs(projects: &PytestProjects) -> Vec<&ConfigFile> {
    projects
        .configs()
        .filter(|config| {
            projects
                .config_for(&config.path)
                .is_some_and(|governing| governing.path == config.path)
        })
        .collect()
}

fn outer_runs(
    ctx: &ReducerContext<'_>,
    governing: &[&ConfigFile],
    tracked: &[String],
) -> Vec<OuterRun> {
    let root_has_config = governing.iter().any(|config| config.dir.is_empty());
    let default_root_run = (!root_has_config).then_some(REPOSITORY_ROOT);
    governing
        .iter()
        .filter(|config| config.parsed)
        .map(|config| config.dir.as_str())
        .chain(default_root_run)
        .filter(|rootdir| {
            governing
                .iter()
                .any(|nested| below(&nested.dir, rootdir).is_some())
        })
        .map(|rootdir| OuterRun {
            rootdir: rootdir.to_string(),
            without_nested_configs: PytestProjects::discover(
                ctx.vfs,
                &ctx.root.join(rootdir),
                &tracked_without_nested_configs(tracked, rootdir),
            ),
        })
        .collect()
}

fn tracked_without_nested_configs(tracked: &[String], rootdir: &str) -> Vec<String> {
    tracked
        .iter()
        .filter_map(|path| below(path, rootdir))
        .filter(|path| !(path.contains('/') && CONFIG_FILE_NAMES.contains(&file_name(path))))
        .map(str::to_string)
        .collect()
}

fn rootdirs_of_test(
    projects: &PytestProjects,
    scoped: &ScopeCache<'_>,
    governing: &[&ConfigFile],
    outer_runs: &[OuterRun],
    path: &str,
) -> Vec<String> {
    let is_test = scoped.is_test_file(path);
    let nearest = match is_test.then(|| projects.config_for(path)) {
        None => None,
        Some(None) => Some(REPOSITORY_ROOT.to_string()),
        Some(Some(config)) => config.parsed.then(|| config.dir.clone()),
    };
    let reached_from_outside = if is_test {
        rootdirs_that_reach_from_outside(scoped, governing, path)
    } else {
        Vec::new()
    };
    let mut rootdirs: Vec<String> = outer_runs
        .iter()
        .filter(|run| run.collects(path))
        .map(|run| run.rootdir.clone())
        .chain(nearest)
        .chain(reached_from_outside)
        .collect();
    rootdirs.sort_unstable();
    rootdirs.dedup();
    rootdirs
}

fn rootdirs_that_reach_from_outside(
    scoped: &ScopeCache<'_>,
    governing: &[&ConfigFile],
    path: &str,
) -> Vec<String> {
    let config_files_of_each_run = scoped.config_files(path);
    governing
        .iter()
        .filter(|config| config.parsed && below(path, &config.dir).is_none())
        .filter(|config| config_files_of_each_run.contains(&config.path))
        .map(|config| config.dir.clone())
        .collect()
}

fn node_ids_outside_rootdirs(
    projects: &PytestProjects,
    rootdirs: &[String],
    path: &str,
) -> HashMap<String, String> {
    rootdirs
        .iter()
        .filter(|rootdir| below(path, rootdir).is_none())
        .filter_map(|rootdir| {
            let initial_paths = projects.initial_paths_outside(rootdir);
            Some((rootdir.clone(), node_id_below(&initial_paths, path)?))
        })
        .collect()
}

fn node_id_below(initial_paths: &BTreeSet<String>, path: &str) -> Option<String> {
    let mut node_ids = initial_paths.iter().filter_map(|initial_path| {
        if initial_path == path {
            Some("")
        } else {
            below(path, initial_path)
        }
    });
    let node_id = node_ids.next()?;
    node_ids.next().is_none().then(|| node_id.to_string())
}

fn below<'p>(path: &'p str, directory: &str) -> Option<&'p str> {
    let rest = if directory.is_empty() {
        path
    } else {
        path.strip_prefix(directory)?.strip_prefix('/')?
    };
    (!rest.is_empty()).then_some(rest)
}

pub(super) fn is_config_file(path: &str) -> bool {
    CONFIG_FILE_NAMES.contains(&file_name(path))
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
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

fn report_untainted_sites(ctx: &mut ReducerContext<'_>) {
    let mut reports: Vec<(String, u32, Diagnostic)> = Vec::new();
    for (_file_id, fact) in ctx.facts.iter() {
        let path = fact.path.as_str();
        for site in fact.annotations.get(&PYTHON_SITES).unwrap_or_default() {
            let what = match site.kind {
                PythonSiteKind::ExecOrEval => "exec or eval of code that soll cannot read",
                PythonSiteKind::SysModulesWrite => "a write to sys.modules",
                _ => continue,
            };
            reports.push((
                path.to_string(),
                site.start,
                Diagnostic::new(
                    ErrorCode::UnresolvedImport,
                    format!("'{path}' has {what}; soll does not follow it and selects no extra tests for it"),
                )
                .with_file(path)
                .with_span(Span {
                    start: site.start,
                    end: site.end,
                })
                .with_location(LineColumn {
                    line: site.line,
                    column: site.column,
                }),
            ));
        }
    }
    reports.sort_by(|left, right| (&left.0, left.1).cmp(&(&right.0, right.1)));
    for (_path, _start, report) in reports {
        ctx.diagnostics.push(report);
    }
}

fn mark_unread_entry_points(ctx: &mut ReducerContext<'_>, projects: &PytestProjects) {
    for unread in projects.unread_entry_points() {
        let manifest_node = node_of(ctx, &unread.declared_in);
        if let Some(node) = ctx.graph.node_mut(manifest_node) {
            node.annotations.set(&PYTEST_UNREAD_ENTRY_POINTS, &true);
        }
        for reference in &unread.references {
            let reference_node = node_of(ctx, reference);
            if let Some(node) = ctx.graph.node_mut(reference_node) {
                node.annotations.set(&PYTEST_ENTRY_POINT_REFERENCE, &true);
            }
        }
    }
}

fn mark_governing_configs(ctx: &mut ReducerContext<'_>, governing: &[&ConfigFile]) {
    for config in governing {
        let config_node = node_of(ctx, &config.path);
        if let Some(node) = ctx.graph.node_mut(config_node) {
            node.annotations.set(&PYTEST_CONFIG_PARSED, &config.parsed);
            if let Some(option) = checker_plugin_option(&config.settings.addopts) {
                node.annotations
                    .set(&PYTEST_CHECKER_PLUGIN, &option.to_string());
            }
        }
    }
}

fn checker_plugin_option(addopts: &AddOpts) -> Option<&'static str> {
    if addopts
        .checkers
        .iter()
        .any(|checker| checker == MYPY_CHECKER)
    {
        return Some(MYPY_FLAG_OPTION);
    }
    addopts
        .plugins
        .iter()
        .any(|plugin| plugin.trim_start_matches('=') == MYPY_PLUGIN_MODULE)
        .then_some(MYPY_PLUGIN_OPTION)
}

fn mark_after_deselect_hooks(ctx: &mut ReducerContext<'_>) {
    let paths: Vec<String> = ctx
        .facts
        .iter()
        .map(|(_file_id, fact)| fact)
        .filter(|fact| {
            fact.annotations
                .get(&PYTHON_HOOKS)
                .unwrap_or_default()
                .iter()
                .any(|hook| AFTER_DESELECT_HOOKS.contains(&hook.as_str()))
        })
        .map(|fact| fact.path.as_str().to_string())
        .collect();
    for path in paths {
        let hook_node = node_of(ctx, &path);
        if let Some(node) = ctx.graph.node_mut(hook_node) {
            node.annotations.set(&PYTEST_AFTER_DESELECT_HOOK, &true);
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
    let facts = ctx.facts;
    let interner = &*ctx.interner;
    let facts_by_path: HashMap<&str, &FileFact> = facts
        .iter()
        .map(|(_file_id, fact)| (fact.path.as_str(), fact))
        .collect();
    let import_records = |path: &str| {
        let fact = facts_by_path.get(path)?;
        Some(followed_file(fact, interner))
    };
    let mut files = Vec::new();
    for plugin in plugins {
        let mut roots = project_roots.clone();
        roots.extend(sys_path_of(projects, &plugin.declared_in));
        let resolver = PythonResolver::new(&index, &roots)
            .reading_files(ctx.root, ctx.vfs)
            .with_import_records(&import_records);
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
