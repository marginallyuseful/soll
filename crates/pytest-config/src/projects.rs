use crate::addopts::ImportMode;
use crate::config::{
    entry_point_modules, load, setup_cfg_entry_point_modules, ConfigFile, ConfigKind, Diagnostic,
    CONFIG_NAMES,
};
use crate::fnmatch::{path_may_match, path_surely_matches};
use crate::glob;
use crate::paths::{
    directories_of, display_dir, file_name, is_below, join, join_normalized, parent,
};
use crate::settings::Settings;
use soll_core::vfs::Vfs;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use toml::Table;

const DEFAULT_DOCTEST_GLOB: &str = "test*.txt";

/// A module that pytest loads for the whole session, and the file that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginModule {
    pub module: String,
    pub declared_in: String,
}

#[derive(Default)]
struct SessionFiles {
    basedirs: BTreeSet<String>,
    conftests: BTreeSet<String>,
}

#[derive(Clone, Copy)]
enum PytestMajor {
    Eight,
    Nine,
}

fn governs(kind: ConfigKind, major: PytestMajor) -> bool {
    match major {
        PytestMajor::Nine => kind != ConfigKind::RootOnly,
        PytestMajor::Eight => matches!(
            kind,
            ConfigKind::PytestIni
                | ConfigKind::DotPytestIni
                | ConfigKind::PyprojectIniOptions
                | ConfigKind::ToxIni
                | ConfigKind::SetupCfg
        ),
    }
}

struct Scope<'a> {
    dir: String,
    settings: &'a Settings,
    config: Option<&'a ConfigFile>,
    roots: Vec<String>,
}

impl Scope<'_> {
    fn is_unparsed(&self) -> bool {
        self.config.is_some_and(|config| !config.parsed)
    }

    fn is_same(&self, other: &Scope) -> bool {
        self.dir == other.dir
            && self.roots == other.roots
            && self.config.map(|config| &config.path) == other.config.map(|config| &config.path)
    }
}

/// The pytest configuration of a repository, read once from the tracked files.
/// Query it per path. Soll uses it to add the edges that no import statement names.
pub struct PytestProjects {
    configs: BTreeMap<String, Vec<ConfigFile>>,
    tracked: HashSet<String>,
    plugin_modules: Vec<PluginModule>,
    doctest_skipped: HashSet<String>,
    defaults: Settings,
    diagnostics: Vec<Diagnostic>,
    testpath_roots: HashMap<String, Vec<String>>,
    session_files: HashMap<String, SessionFiles>,
}

fn read(vfs: &dyn Vfs, root: &Path, path: &str, diagnostics: &mut Vec<Diagnostic>) -> String {
    vfs.read_to_string(&root.join(path))
        .unwrap_or_else(|error| {
            diagnostics.push(Diagnostic {
                file: path.to_string(),
                reason: format!("cannot read file: {error}"),
            });
            String::new()
        })
}

fn configs_in_directory(
    vfs: &dyn Vfs,
    root: &Path,
    dir: &str,
    tracked: &HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<ConfigFile> {
    let mut found = Vec::new();
    for name in CONFIG_NAMES {
        let path = join(dir, name);
        if !tracked.contains(&path) {
            continue;
        }
        let text = read(vfs, root, &path, diagnostics);
        found.extend(load(dir, name, &text, diagnostics));
    }
    found
}

impl PytestProjects {
    /// Finds every config file, entry point plugin and doctest exclusion in the tracked files.
    /// `tracked` holds root-relative paths; files are read through `vfs` below `root`.
    pub fn discover(vfs: &dyn Vfs, root: &Path, tracked: &[String]) -> Self {
        let mut diagnostics = Vec::new();
        let tracked_set: HashSet<String> = tracked.iter().cloned().collect();
        let dirs: BTreeSet<&str> = tracked
            .iter()
            .filter(|path| CONFIG_NAMES.contains(&file_name(path)))
            .map(|path| parent(path))
            .collect();
        let mut configs = BTreeMap::new();
        for dir in dirs {
            let found = configs_in_directory(vfs, root, dir, &tracked_set, &mut diagnostics);
            if !found.is_empty() {
                configs.insert(dir.to_string(), found);
            }
        }

        let mut plugin_modules: Vec<PluginModule> = configs
            .values()
            .flatten()
            .flat_map(|config| {
                config
                    .settings
                    .addopts
                    .plugins
                    .iter()
                    .map(|module| PluginModule {
                        module: module.clone(),
                        declared_in: config.path.clone(),
                    })
            })
            .collect();
        for path in tracked.iter() {
            let outcome = match file_name(path) {
                "pyproject.toml" => read(vfs, root, path, &mut diagnostics)
                    .parse::<Table>()
                    .map_err(|error| error.message().to_string())
                    .and_then(|document| entry_point_modules(&document)),
                "setup.cfg" => {
                    setup_cfg_entry_point_modules(&read(vfs, root, path, &mut diagnostics))
                }
                _ => continue,
            };
            match outcome {
                Ok(modules) => {
                    plugin_modules.extend(modules.into_iter().map(|module| PluginModule {
                        module,
                        declared_in: path.clone(),
                    }))
                }
                Err(reason) => {
                    let already_reported = diagnostics.iter().any(|d| d.file == *path);
                    if !already_reported {
                        diagnostics.push(Diagnostic {
                            file: path.clone(),
                            reason,
                        });
                    }
                }
            }
        }
        plugin_modules
            .sort_by(|a, b| (&a.module, &a.declared_in).cmp(&(&b.module, &b.declared_in)));
        plugin_modules.dedup();

        let mut doctest_skipped = HashSet::new();
        for path in tracked.iter().filter(|path| file_name(path) == "setup.py") {
            let text = read(vfs, root, path, &mut diagnostics);
            if text.contains("setuptools") || text.contains("distutils") {
                doctest_skipped.insert(path.clone());
            }
            if text.contains("pytest11") {
                diagnostics.push(Diagnostic {
                    file: path.clone(),
                    reason: "pytest11 entry points in setup.py are not read".to_string(),
                });
            }
        }

        let mut projects = PytestProjects {
            configs,
            tracked: tracked_set,
            plugin_modules,
            doctest_skipped,
            defaults: Settings::default(),
            diagnostics,
            testpath_roots: HashMap::new(),
            session_files: HashMap::new(),
        };
        projects.testpath_roots = projects.resolve_testpaths();
        projects.session_files = projects.index_session_files();
        projects
    }

    /// Returns the problems found while reading, such as config files that do not parse.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns every config file found, ordered by directory.
    pub fn configs(&self) -> impl Iterator<Item = &ConfigFile> {
        self.configs.values().flatten()
    }

    /// Returns the config file that governs `path` in pytest 9: the nearest ancestor directory with a config.
    /// A `pyproject.toml` without a pytest table counts only when no real config exists above.
    pub fn config_for(&self, path: &str) -> Option<&ConfigFile> {
        let dirs = directories_of(path);
        let nearest = |wanted: fn(&ConfigFile) -> bool| {
            dirs.iter()
                .rev()
                .filter_map(|dir| self.configs.get(dir))
                .flatten()
                .find(|config| wanted(config))
        };
        nearest(|config| config.kind != ConfigKind::RootOnly)
            .or_else(|| nearest(|config| config.kind == ConfigKind::RootOnly))
    }

    fn governing(&self, dir: &str, major: PytestMajor) -> Option<&ConfigFile> {
        self.configs
            .get(dir)?
            .iter()
            .find(|config| governs(config.kind, major))
    }

    fn scope<'a>(&'a self, config: Option<&'a ConfigFile>, invocation: &str) -> Scope<'a> {
        let dir = config.map_or(invocation, |config| config.dir.as_str());
        let roots = match config {
            Some(config) if config.dir == invocation => self
                .testpath_roots
                .get(&config.path)
                .cloned()
                .unwrap_or_else(|| vec![invocation.to_string()]),
            _ => vec![invocation.to_string()],
        };
        Scope {
            dir: dir.to_string(),
            settings: config.map_or(&self.defaults, |config| &config.settings),
            config,
            roots,
        }
    }

    fn has_config_file(&self, dir: &str) -> bool {
        CONFIG_NAMES
            .iter()
            .any(|name| self.tracked.contains(&join(dir, name)))
    }

    fn scopes_of(&self, path: &str) -> Vec<Scope<'_>> {
        let dirs = directories_of(path);
        let mut scopes: Vec<Scope> = Vec::new();
        for major in [PytestMajor::Nine, PytestMajor::Eight] {
            for (index, invocation) in dirs.iter().enumerate() {
                if !invocation.is_empty() && !self.has_config_file(invocation) {
                    continue;
                }
                let config = dirs[..=index]
                    .iter()
                    .rev()
                    .find_map(|dir| self.governing(dir, major));
                let scope = self.scope(config, invocation);
                if !scopes.iter().any(|known| known.is_same(&scope)) {
                    scopes.push(scope);
                }
            }
        }
        scopes
    }

    fn existing_paths(&self) -> BTreeSet<String> {
        let mut existing = BTreeSet::from([String::new()]);
        for path in &self.tracked {
            existing.extend(directories_of(path));
            existing.insert(path.clone());
        }
        existing
    }

    fn resolve_testpaths(&self) -> HashMap<String, Vec<String>> {
        let configured: Vec<&ConfigFile> = self
            .configs()
            .filter(|config| !config.settings.testpaths.is_empty())
            .collect();
        if configured.is_empty() {
            return HashMap::new();
        }
        let existing = self.existing_paths();
        let mut resolved = HashMap::new();
        for config in configured {
            let mut matched = BTreeSet::new();
            for entry in &config.settings.testpaths {
                if let Some(pattern) = join_normalized(&config.dir, entry) {
                    matched.extend(
                        existing
                            .iter()
                            .filter(|path| glob::matches(&pattern, path))
                            .cloned(),
                    );
                }
            }
            if !matched.is_empty() {
                resolved.insert(config.path.clone(), matched.into_iter().collect());
            }
        }
        resolved
    }

    fn is_walked_directory(&self, dir: &str, settings: &Settings) -> bool {
        let excluded = settings
            .norecursedirs
            .iter()
            .any(|pattern| path_surely_matches(pattern, dir));
        let virtualenv = self.tracked.contains(&join(dir, "pyvenv.cfg"))
            || self.tracked.contains(&join(dir, "conda-meta/history"));
        !excluded && !virtualenv
    }

    fn is_collected(&self, scope: &Scope, path: &str) -> bool {
        scope.roots.iter().any(|root| {
            root == path
                || (is_below(path, root)
                    && directories_of(path)
                        .iter()
                        .filter(|dir| is_below(dir, root))
                        .all(|dir| self.is_walked_directory(dir, scope.settings)))
        })
    }

    fn collects(&self, scope: &Scope, path: &str) -> bool {
        scope.is_unparsed()
            || (self.is_collected(scope, path)
                && self.is_item_file(path, scope.settings, scope.roots.iter().any(|r| r == path)))
    }

    fn loads_conftest(&self, scope: &Scope, conftest: &str) -> bool {
        let dir = parent(conftest);
        scope.is_unparsed()
            || scope
                .roots
                .iter()
                .any(|root| root == dir || is_below(root, dir))
            || self.is_collected(scope, conftest)
    }

    /// Tells whether some full pytest run collects `path` as a test item file.
    /// A run from any ancestor directory uses one config for the whole session, and soll takes the union.
    pub fn is_test_file(&self, path: &str) -> bool {
        self.scopes_of(path)
            .iter()
            .any(|scope| self.collects(scope, path))
    }

    fn is_item_file(&self, path: &str, settings: &Settings, initial: bool) -> bool {
        let is_python = path.ends_with(".py");
        let python_file = is_python
            && (initial
                || settings
                    .python_files
                    .iter()
                    .any(|pattern| path_may_match(pattern, path)));
        let checked = settings.addopts.source_checkers && (is_python || path.ends_with(".pyi"));
        let doctest_source = settings.addopts.doctest_modules
            && is_python
            && file_name(path) != "__main__.py"
            && !self.doctest_skipped.contains(path);
        let default_globs = [DEFAULT_DOCTEST_GLOB.to_string()];
        let globs = if settings.addopts.doctest_globs.is_empty() {
            &default_globs[..]
        } else {
            &settings.addopts.doctest_globs[..]
        };
        let doctest_file = (initial && (path.ends_with(".txt") || path.ends_with(".rst")))
            || globs.iter().any(|glob| path_may_match(glob, path));
        python_file || checked || doctest_source || doctest_file
    }

    fn index_session_files(&self) -> HashMap<String, SessionFiles> {
        let scope_dirs: HashSet<&str> = std::iter::once("")
            .chain(
                self.tracked
                    .iter()
                    .filter(|path| CONFIG_NAMES.contains(&file_name(path)))
                    .map(|path| parent(path)),
            )
            .collect();
        let mut index: HashMap<String, SessionFiles> = HashMap::new();
        for path in &self.tracked {
            let is_conftest = file_name(path) == "conftest.py";
            if !is_conftest && !path.ends_with(".py") {
                continue;
            }
            let scopes = self.scopes_of(path);
            let in_session = scopes.iter().any(|scope| {
                if is_conftest {
                    self.loads_conftest(scope, path)
                } else {
                    self.collects(scope, path)
                }
            });
            if !in_session {
                continue;
            }
            let basedir = self.basedir(path);
            for dir in directories_of(path) {
                if scope_dirs.contains(dir.as_str()) {
                    let files = index.entry(dir).or_default();
                    files.basedirs.insert(basedir.clone());
                    if is_conftest {
                        files.conftests.insert(path.clone());
                    }
                }
            }
        }
        index
    }

    /// Returns the tracked conftest.py files in the directory of `path` and each ancestor.
    /// The order is root first, like pytest's load order. Soll ignores confcutdir, which CI can set.
    pub fn conftest_chain(&self, path: &str) -> Vec<String> {
        directories_of(path)
            .iter()
            .map(|dir| join(dir, "conftest.py"))
            .filter(|conftest| self.tracked.contains(conftest))
            .collect()
    }

    /// Returns each conftest.py that a full run loads in the session of `path`, ordered by path.
    /// Its session hooks can act on `path` from another directory. It includes the `conftest_chain`.
    pub fn session_conftests(&self, path: &str) -> Vec<String> {
        let mut found: BTreeSet<String> = self.conftest_chain(path).into_iter().collect();
        for scope in self.scopes_of(path) {
            if let Some(files) = self.session_files.get(&scope.dir) {
                found.extend(files.conftests.iter().cloned());
            }
        }
        found.into_iter().collect()
    }

    /// Returns the plugin modules named by `-p` in addopts and by pytest11 entry points.
    /// Pytest loads them for the whole session, so every test of the project depends on them.
    pub fn plugin_modules(&self) -> &[PluginModule] {
        &self.plugin_modules
    }

    /// Returns the directories pytest can put on `sys.path` for a test at `path`.
    /// Prepend and append add the basedir of each loaded conftest and of each file collected in the session.
    pub fn sys_path_roots(&self, path: &str) -> Vec<String> {
        let mut roots = Vec::new();
        for scope in self.scopes_of(path) {
            if scope.settings.addopts.import_mode != ImportMode::Importlib {
                roots.push(self.basedir(path));
                roots.extend(
                    self.conftest_chain(path)
                        .iter()
                        .map(|conftest| self.basedir(conftest)),
                );
                if let Some(files) = self.session_files.get(&scope.dir) {
                    roots.extend(files.basedirs.iter().cloned());
                }
            }
            roots.extend(
                scope
                    .settings
                    .pythonpath
                    .iter()
                    .filter_map(|entry| join_normalized(&scope.dir, entry)),
            );
        }
        let mut seen = HashSet::new();
        roots.retain(|root| seen.insert(root.clone()));
        roots.iter().map(|root| display_dir(root)).collect()
    }

    fn basedir(&self, path: &str) -> String {
        let mut dir = parent(path);
        while !dir.is_empty() && self.tracked.contains(&join(dir, "__init__.py")) {
            dir = parent(dir);
        }
        dir.to_string()
    }

    /// Returns the tracked files named like a config file in the directory of `path` and each ancestor.
    /// It includes files that do not govern now, because an edit can make them govern.
    pub fn config_files(&self, path: &str) -> Vec<String> {
        directories_of(path)
            .iter()
            .flat_map(|dir| CONFIG_NAMES.iter().map(move |name| join(dir, name)))
            .filter(|config| self.tracked.contains(config))
            .collect()
    }
}
