//! GraphReducer for the files that pytest loads without an import statement.

use std::collections::{BTreeMap, BTreeSet};

use soll_core::annotations::Annotations;
use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::{FileId, RootRelativePath};
use soll_core::{LineColumn, Span};
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge, FileNode};
use soll_parser::python::{PythonSiteKind, PYTHON_HOOKS, PYTHON_SESSION_PLUGINS, PYTHON_SITES};
use soll_pytest_config::{ConfigFile, PytestProjects, Settings};
use soll_resolver::python::{PythonResolution, PythonResolver};
use soll_resolver::python_index::{PythonModuleIndex, PythonRoots};

use super::{
    ancestors, parent, sys_path_of, PYTEST_COLLECTION_ROOTS, PYTEST_CONFIG_PARSED,
    PYTEST_DECLARES_PLUGINS, PYTEST_NESTED_CONFTEST, PYTEST_SESSION_CONFTEST, PYTEST_STARTUP_HOOKS,
    PYTEST_TEST, PYTEST_UNREAD_ENTRY_POINTS,
};

const PYTHON_SUFFIX: &str = ".py";
const CONFTEST: &str = "conftest.py";
const PACKAGE_INIT: &str = "__init__.py";
const SETUP_SCRIPT: &str = "setup.py";
const ENTRY_POINT_GROUP: &str = "pytest11";
const NO_IMPORTER: &str = "";
const REPOSITORY_ROOT: &str = "";
const STARTUP_HOOKS: [&str; 2] = ["pytest_addoption", "pytest_configure"];
const GLOB_CHARACTERS: [char; 3] = ['*', '?', '['];
const NODE_ID_SEPARATOR: &str = "::";
const TEST_DIRECTORY_PREFIX: &str = "test";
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
        if !tracked.iter().any(|path| path.ends_with(PYTHON_SUFFIX)) {
            return;
        }
        let projects = PytestProjects::discover(ctx.vfs, ctx.root, &tracked);
        let governing = governing_configs(&projects);
        let outer_runs = outer_runs(ctx, &governing, &tracked);
        report_config_problems(ctx, &projects);
        report_untainted_sites(ctx);
        mark_unread_entry_points(ctx, &projects);
        mark_governing_configs(ctx, &governing);

        let plugin_declarations = test_files_that_declare_plugins(ctx, &projects);
        let mut loaded_for_each_test = plugin_module_files(ctx, &projects, &tracked);
        loaded_for_each_test.extend(plugin_declarations.iter().cloned());
        let mut rootdirs_of_conftest: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

        for path in &tracked {
            let rootdirs = rootdirs_of_test(&projects, &governing, &outer_runs, path);
            let is_test = !rootdirs.is_empty();
            if !is_test && !is_conftest(path) {
                continue;
            }
            let mut loaded: BTreeSet<String> = package_init_files(&tracked, path).collect();
            if is_test {
                let session_conftests = projects.session_conftests(path);
                for conftest in &session_conftests {
                    rootdirs_of_conftest
                        .entry(conftest.clone())
                        .or_default()
                        .extend(rootdirs.iter().cloned());
                }
                loaded.extend(session_conftests);
                loaded.extend(projects.config_files(path));
                loaded.extend(loaded_for_each_test.iter().cloned());
            }
            loaded.remove(path);

            let from = node_of(ctx, path);
            if let (true, Some(node)) = (is_test, ctx.graph.node_mut(from)) {
                node.annotations.set(&PYTEST_TEST, &rootdirs);
                if plugin_declarations.binary_search(path).is_ok() {
                    node.annotations.set(&PYTEST_DECLARES_PLUGINS, &true);
                }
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
        mark_nested_conftests(ctx, &governing, &tracked, &rootdirs_of_conftest);
        mark_session_conftests(ctx, rootdirs_of_conftest);
    }
}

enum InitialPath {
    Exact(String),
    Glob { static_prefix: String },
}

impl InitialPath {
    fn parse(config_dir: &str, entry: &str) -> Option<Self> {
        let entry = entry.split(NODE_ID_SEPARATOR).next().unwrap_or(entry);
        let path = normalized_join(config_dir, entry)?;
        let names: Vec<&str> = path.split('/').filter(|name| !name.is_empty()).collect();
        match names.iter().position(|name| name.contains(GLOB_CHARACTERS)) {
            None => Some(Self::Exact(names.join("/"))),
            Some(first_glob) => Some(Self::Glob {
                static_prefix: names[..first_glob].join("/"),
            }),
        }
    }

    fn collection_root(&self) -> &str {
        match self {
            Self::Exact(path) => path,
            Self::Glob { static_prefix } => static_prefix,
        }
    }

    fn loads_at_startup(&self, tracked: &[String], conftest: &str) -> bool {
        let directory = parent(conftest);
        match self {
            Self::Exact(path) if tracked.binary_search(path).is_ok() => {
                ancestors(parent(path)).any(|ancestor| ancestor == directory)
            }
            Self::Exact(path) => {
                ancestors(path).any(|ancestor| ancestor == directory)
                    || (parent(directory) == path
                        && !directory.is_empty()
                        && file_name(directory).starts_with(TEST_DIRECTORY_PREFIX))
            }
            Self::Glob { static_prefix } => {
                ancestors(static_prefix).any(|ancestor| ancestor == directory)
            }
        }
    }
}

fn initial_paths_of_full_run(config_dir: &str, settings: Option<&Settings>) -> Vec<InitialPath> {
    let entries = settings.map_or(&[][..], |settings| {
        if settings.addopts.initial_paths.is_empty() {
            &settings.testpaths[..]
        } else {
            &settings.addopts.initial_paths[..]
        }
    });
    let paths: Vec<InitialPath> = entries
        .iter()
        .filter_map(|entry| InitialPath::parse(config_dir, entry))
        .collect();
    if paths.is_empty() {
        vec![InitialPath::Exact(config_dir.to_string())]
    } else {
        paths
    }
}

fn normalized_join(directory: &str, path: &str) -> Option<String> {
    let mut names: Vec<&str> = directory
        .split('/')
        .filter(|name| !name.is_empty())
        .collect();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                names.pop()?;
            }
            name => names.push(name),
        }
    }
    Some(names.join("/"))
}

fn initial_paths_of_rootdir(governing: &[&ConfigFile], rootdir: &str) -> Vec<InitialPath> {
    let settings = governing
        .iter()
        .find(|config| config.dir == rootdir)
        .map(|config| &config.settings);
    initial_paths_of_full_run(rootdir, settings)
}

fn mark_nested_conftests(
    ctx: &mut ReducerContext<'_>,
    governing: &[&ConfigFile],
    tracked: &[String],
    rootdirs_of_conftest: &BTreeMap<String, BTreeSet<String>>,
) {
    let load_effects = conftest_load_effects(ctx);
    for (conftest, rootdirs) in rootdirs_of_conftest {
        let Some((declares_plugins, startup_hooks)) = load_effects.get(conftest.as_str()) else {
            continue;
        };
        let nested_in: Vec<String> = rootdirs
            .iter()
            .filter(|rootdir| {
                !initial_paths_of_rootdir(governing, rootdir)
                    .iter()
                    .any(|initial| initial.loads_at_startup(tracked, conftest))
            })
            .cloned()
            .collect();
        if nested_in.is_empty() {
            continue;
        }
        let conftest_node = node_of(ctx, conftest);
        if let Some(node) = ctx.graph.node_mut(conftest_node) {
            node.annotations.set(&PYTEST_NESTED_CONFTEST, &nested_in);
            if *declares_plugins {
                node.annotations.set(&PYTEST_DECLARES_PLUGINS, &true);
            }
            if !startup_hooks.is_empty() {
                node.annotations.set(&PYTEST_STARTUP_HOOKS, startup_hooks);
            }
        }
    }
}

fn conftest_load_effects(ctx: &ReducerContext<'_>) -> BTreeMap<String, (bool, Vec<String>)> {
    ctx.facts
        .iter()
        .map(|(_file_id, fact)| fact)
        .filter(|fact| is_conftest(fact.path.as_str()))
        .filter_map(|fact| {
            let declares_plugins = fact.annotations.has(&PYTHON_SESSION_PLUGINS);
            let mut startup_hooks: Vec<String> = fact
                .annotations
                .get(&PYTHON_HOOKS)
                .unwrap_or_default()
                .into_iter()
                .filter(|hook| STARTUP_HOOKS.contains(&hook.as_str()))
                .collect();
            startup_hooks.sort_unstable();
            startup_hooks.dedup();
            (declares_plugins || !startup_hooks.is_empty()).then(|| {
                (
                    fact.path.as_str().to_string(),
                    (declares_plugins, startup_hooks),
                )
            })
        })
        .collect()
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
    governing: &[&ConfigFile],
    outer_runs: &[OuterRun],
    path: &str,
) -> Vec<String> {
    let is_test = projects.is_test_file(path);
    let nearest = match (is_test, projects.config_for(path)) {
        (false, _) => None,
        (true, None) => Some(REPOSITORY_ROOT.to_string()),
        (true, Some(config)) => config.parsed.then(|| config.dir.clone()),
    };
    let reached_from_outside = if is_test {
        rootdirs_that_reach_from_outside(projects, governing, path)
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
    projects: &PytestProjects,
    governing: &[&ConfigFile],
    path: &str,
) -> Vec<String> {
    let config_files_of_each_run = projects.config_files(path);
    governing
        .iter()
        .filter(|config| config.parsed && below(path, &config.dir).is_none())
        .filter(|config| config_files_of_each_run.contains(&config.path))
        .map(|config| config.dir.clone())
        .collect()
}

fn below<'p>(path: &'p str, directory: &str) -> Option<&'p str> {
    let rest = if directory.is_empty() {
        path
    } else {
        path.strip_prefix(directory)?.strip_prefix('/')?
    };
    (!rest.is_empty()).then_some(rest)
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
    let setup_scripts: BTreeSet<String> = projects
        .diagnostics()
        .iter()
        .filter(|problem| {
            file_name(&problem.file) == SETUP_SCRIPT && problem.reason.contains(ENTRY_POINT_GROUP)
        })
        .map(|problem| problem.file.clone())
        .collect();
    for setup_script in setup_scripts {
        let setup_node = node_of(ctx, &setup_script);
        if let Some(node) = ctx.graph.node_mut(setup_node) {
            node.annotations.set(&PYTEST_UNREAD_ENTRY_POINTS, &true);
        }
    }
}

fn mark_governing_configs(ctx: &mut ReducerContext<'_>, governing: &[&ConfigFile]) {
    for config in governing {
        let config_node = node_of(ctx, &config.path);
        let collection_roots: Vec<String> =
            initial_paths_of_full_run(&config.dir, Some(&config.settings))
                .iter()
                .map(|initial| initial.collection_root().to_string())
                .collect();
        if let Some(node) = ctx.graph.node_mut(config_node) {
            node.annotations.set(&PYTEST_CONFIG_PARSED, &config.parsed);
            node.annotations
                .set(&PYTEST_COLLECTION_ROOTS, &collection_roots);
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
