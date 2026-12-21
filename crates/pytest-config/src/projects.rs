use crate::addopts::ImportMode;
use crate::config::{load, ConfigFile, ConfigKind, Diagnostic, CONFIG_NAMES};
use crate::entry_points::{classify_entry_points, is_entry_point_manifest};
use crate::fnmatch::{fnmatch, path_may_match, path_surely_matches};
use crate::glob::{self, Case};
use crate::paths::{
    directories_of, display_dir, file_name, is_below, join, join_normalized, parent,
};
use crate::settings::Settings;
use soll_core::vfs::Vfs;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

const DEFAULT_DOCTEST_GLOB: &str = "test*.txt";

/// A module that pytest loads for the whole session, and the file that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginModule {
    pub module: String,
    pub declared_in: String,
}

/// A manifest whose `pytest11` declarations soll flags but does not resolve to modules.
/// `references` holds the files that the declaration names, such as the file of `entry_points = file: ep.cfg`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadEntryPoints {
    pub declared_in: String,
    pub references: Vec<String>,
}

struct OutsideSession {
    config_path: String,
    dir: String,
    roots: Vec<String>,
}

impl OutsideSession {
    fn reaches(&self, path: &str) -> bool {
        let is_conftest = file_name(path) == "conftest.py";
        self.roots.iter().any(|root| {
            root == path || is_below(path, root) || (is_conftest && is_below(root, parent(path)))
        })
    }
}

/// One part of the `sys.path` list that [`PytestProjects::sys_path_parts`] returns.
///
/// `Own` has directories that belong to one file. `Session` has the basedirs of all files that one
/// session collects. Each file of the session gets the same basedirs, so a caller can share them.
#[derive(Debug)]
pub enum SysPathPart<'p> {
    Own(Vec<String>),
    Session {
        directory: String,
        basedirs: &'p BTreeSet<String>,
    },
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Variant {
    Base,
    Overridden,
}

fn doctest_globs(settings: &Settings) -> impl Iterator<Item = &str> {
    let configured = settings.addopts.doctest_globs.iter().map(String::as_str);
    let default = settings
        .addopts
        .doctest_globs
        .is_empty()
        .then_some(DEFAULT_DOCTEST_GLOB);
    configured.chain(default)
}

const READ_DOCTEST_SUFFIXES: [&str; 3] = [".txt", ".rst", ".md"];

fn unread_doctest_files(
    configs: &BTreeMap<String, Vec<ConfigFile>>,
    tracked: &[String],
) -> Vec<(Diagnostic, String)> {
    let mut reports = Vec::new();
    for config in configs.values().flatten() {
        let globs: BTreeSet<&str> = variants_of(config)
            .iter()
            .flat_map(|(_, settings)| settings.addopts.doctest_globs.iter())
            .map(String::as_str)
            .collect();
        let unread = tracked.iter().filter(|path| {
            !READ_DOCTEST_SUFFIXES
                .iter()
                .any(|suffix| path.ends_with(suffix))
                && globs.iter().any(|glob| path_may_match(glob, path))
        });
        reports.extend(unread.map(|path| {
            let report = Diagnostic {
                file: config.path.clone(),
                reason: format!(
                    "--doctest-glob: soll reads doctest examples only in .txt, .rst and .md files, \
                     so it cannot see the imports of {path}"
                ),
            };
            (report, path.clone())
        }));
    }
    reports
}

fn variants_of(config: &ConfigFile) -> Vec<(Variant, &Settings)> {
    let mut variants = vec![(Variant::Base, &config.settings)];
    if let Some(overridden) = config.settings.override_variant.as_deref() {
        variants.push((Variant::Overridden, overridden));
    }
    variants
}

struct Scope<'a> {
    dir: String,
    invocation: String,
    variant: Variant,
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
            && self.invocation == other.invocation
            && self.variant == other.variant
            && self.roots == other.roots
            && self.config.map(|config| &config.path) == other.config.map(|config| &config.path)
    }
}

/// The pytest configuration of a repository, read once from the tracked files.
/// Query it per path. Soll uses it to add the edges that no import statement names.
pub struct PytestProjects {
    configs: BTreeMap<String, Vec<ConfigFile>>,
    config_dirs: HashSet<String>,
    tracked: HashSet<String>,
    plugin_modules: Vec<PluginModule>,
    unread_entry_points: Vec<UnreadEntryPoints>,
    doctest_skipped: HashSet<String>,
    unread_doctest_files: BTreeSet<String>,
    defaults: Settings,
    diagnostics: Vec<Diagnostic>,
    testpath_roots: HashMap<(String, Variant), Vec<String>>,
    outside_sessions: Vec<OutsideSession>,
    session_files: HashMap<String, SessionFiles>,
}

struct RootResolver<'a> {
    projects: &'a PytestProjects,
    existing: &'a [&'a str],
    config: &'a ConfigFile,
    settings: &'a Settings,
    unresolved: Vec<String>,
}

impl RootResolver<'_> {
    fn path_roots(&self, entry: &str, globbed: bool, case: Case) -> BTreeSet<String> {
        let entry = if globbed {
            entry.to_string()
        } else {
            glob::escape(entry)
        };
        let Some(pattern) = join_normalized(&glob::escape(&self.config.dir), &entry) else {
            return BTreeSet::new();
        };
        self.existing
            .iter()
            .filter(|path| glob::matches(&pattern, path, case))
            .map(|path| path.to_string())
            .collect()
    }

    fn module_roots(&self, entry: &str) -> BTreeSet<String> {
        if entry.contains('/') {
            return BTreeSet::new();
        }
        let module_path = entry.replace('.', "/");
        let pythonpath = self
            .settings
            .pythonpath
            .iter()
            .filter_map(|dir| join_normalized(&self.config.dir, dir));
        std::iter::once(self.config.dir.clone())
            .chain(pythonpath)
            .filter_map(|dir| join_normalized(&dir, &module_path))
            .flat_map(|base| {
                [
                    (join(&base, "__init__.py"), base.clone()),
                    (format!("{base}.py"), format!("{base}.py")),
                ]
            })
            .filter(|(marker, _)| self.projects.tracked.contains(marker))
            .map(|(_, root)| root)
            .collect()
    }

    fn roots_of(
        &mut self,
        entries: &[String],
        globbed: bool,
        report: bool,
        case: Case,
    ) -> BTreeSet<String> {
        let pyargs = self.settings.addopts.pyargs;
        let mut roots = BTreeSet::new();
        for entry in entries {
            let mut found = self.path_roots(entry, globbed && !pyargs, case);
            if pyargs {
                found.extend(self.module_roots(entry));
                if found.is_empty() && report {
                    self.unresolved.push(entry.clone());
                }
            }
            roots.extend(found);
        }
        roots
    }

    fn resolve(&mut self) -> BTreeSet<String> {
        let settings = self.settings;
        let certain = self.roots_of(
            &settings.addopts.initial_paths,
            false,
            true,
            Case::ExactOrFolded,
        );
        let uncertain = self.roots_of(
            &settings.addopts.uncertain_paths,
            false,
            false,
            Case::ExactOrFolded,
        );
        let mut roots: BTreeSet<String> = certain.union(&uncertain).cloned().collect();
        if certain.is_empty() {
            let exact = self.roots_of(&settings.testpaths, true, true, Case::ExactOnly);
            if exact.is_empty() {
                roots.insert(self.config.dir.clone());
            }
            roots.extend(self.roots_of(&settings.testpaths, true, false, Case::ExactOrFolded));
        }
        if !self.unresolved.is_empty() {
            roots.insert(self.config.dir.clone());
        }
        roots
    }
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
        let config_dirs: HashSet<String> = dirs.iter().map(|dir| dir.to_string()).collect();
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
        let mut unread_entry_points = Vec::new();
        for path in tracked.iter().filter(|path| is_entry_point_manifest(path)) {
            let declarations =
                classify_entry_points(path, &read(vfs, root, path, &mut diagnostics));
            plugin_modules.extend(declarations.modules.into_iter().map(|module| PluginModule {
                module,
                declared_in: path.clone(),
            }));
            let Some(reason) = declarations.unread else {
                continue;
            };
            if !diagnostics.iter().any(|d| d.file == *path) {
                diagnostics.push(Diagnostic {
                    file: path.clone(),
                    reason,
                });
            }
            unread_entry_points.push(UnreadEntryPoints {
                declared_in: path.clone(),
                references: declarations.references,
            });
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
        }

        let unread_doctest_reports = unread_doctest_files(&configs, tracked);
        let unread_doctest_files = unread_doctest_reports
            .iter()
            .map(|(_, path)| path.clone())
            .collect();
        diagnostics.extend(unread_doctest_reports.into_iter().map(|(report, _)| report));

        let mut projects = PytestProjects {
            configs,
            config_dirs,
            tracked: tracked_set,
            plugin_modules,
            unread_entry_points,
            doctest_skipped,
            unread_doctest_files,
            defaults: Settings::default(),
            diagnostics,
            testpath_roots: HashMap::new(),
            outside_sessions: Vec::new(),
            session_files: HashMap::new(),
        };
        let mut unresolved = Vec::new();
        projects.testpath_roots = projects.resolve_roots(&mut unresolved);
        projects.diagnostics.extend(unresolved);
        projects.outside_sessions = projects.find_outside_sessions();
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

    fn scopes<'a>(&'a self, config: Option<&'a ConfigFile>, invocation: &str) -> Vec<Scope<'a>> {
        let dir = config.map_or(invocation, |config| config.dir.as_str());
        let variants = config.map_or_else(|| vec![(Variant::Base, &self.defaults)], variants_of);
        variants
            .into_iter()
            .map(|(variant, settings)| {
                let roots = match config {
                    Some(config) if config.dir == invocation => self
                        .testpath_roots
                        .get(&(config.path.clone(), variant))
                        .cloned()
                        .unwrap_or_else(|| vec![invocation.to_string()]),
                    _ => vec![invocation.to_string()],
                };
                Scope {
                    dir: dir.to_string(),
                    invocation: invocation.to_string(),
                    variant,
                    settings,
                    config,
                    roots,
                }
            })
            .collect()
    }

    fn has_config_file(&self, dir: &str) -> bool {
        self.config_dirs.contains(dir)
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
                for scope in self.scopes(config, invocation) {
                    if !scopes.iter().any(|known| known.is_same(&scope)) {
                        scopes.push(scope);
                    }
                }
            }
        }
        for session in self
            .outside_sessions
            .iter()
            .filter(|session| session.reaches(path))
        {
            for major in [PytestMajor::Nine, PytestMajor::Eight] {
                let Some(config) = self
                    .governing(&session.dir, major)
                    .filter(|config| config.path == session.config_path)
                else {
                    continue;
                };
                for scope in self.scopes(Some(config), &session.dir) {
                    if !scopes.iter().any(|known| known.is_same(&scope)) {
                        scopes.push(scope);
                    }
                }
            }
        }
        scopes
    }

    fn existing_paths(&self) -> Vec<&str> {
        let mut directories: HashSet<&str> = HashSet::from([""]);
        for path in &self.tracked {
            let mut dir = parent(path);
            while directories.insert(dir) {
                dir = parent(dir);
            }
        }
        let mut existing: Vec<&str> = self
            .tracked
            .iter()
            .map(String::as_str)
            .chain(directories)
            .collect();
        existing.sort_unstable();
        existing.dedup();
        existing
    }

    fn resolve_roots(
        &self,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> HashMap<(String, Variant), Vec<String>> {
        let configured: Vec<(&ConfigFile, Variant, &Settings)> = self
            .configs()
            .flat_map(|config| {
                variants_of(config)
                    .into_iter()
                    .map(move |(variant, settings)| (config, variant, settings))
            })
            .filter(|(_, _, settings)| {
                !settings.testpaths.is_empty()
                    || !settings.addopts.initial_paths.is_empty()
                    || !settings.addopts.uncertain_paths.is_empty()
            })
            .collect();
        if configured.is_empty() {
            return HashMap::new();
        }
        let existing = self.existing_paths();
        let mut resolved = HashMap::new();
        for (config, variant, settings) in configured {
            let mut resolver = RootResolver {
                projects: self,
                existing: &existing,
                config,
                settings,
                unresolved: Vec::new(),
            };
            let roots = resolver.resolve();
            for entry in resolver.unresolved {
                let diagnostic = Diagnostic {
                    file: config.path.clone(),
                    reason: format!(
                        "--pyargs: soll cannot find the module or path {entry}, so it collects the whole directory"
                    ),
                };
                if !diagnostics.contains(&diagnostic) {
                    diagnostics.push(diagnostic);
                }
            }
            if !roots.is_empty() {
                resolved.insert((config.path.clone(), variant), roots.into_iter().collect());
            }
        }
        resolved
    }

    fn find_outside_sessions(&self) -> Vec<OutsideSession> {
        self.configs()
            .flat_map(|config| {
                variants_of(config)
                    .into_iter()
                    .filter_map(move |(variant, _)| {
                        let roots = self.testpath_roots.get(&(config.path.clone(), variant))?;
                        let outside: Vec<String> = roots
                            .iter()
                            .filter(|root| **root != config.dir && !is_below(root, &config.dir))
                            .cloned()
                            .collect();
                        (!outside.is_empty()).then(|| OutsideSession {
                            config_path: config.path.clone(),
                            dir: config.dir.clone(),
                            roots: outside,
                        })
                    })
            })
            .collect()
    }

    fn is_walked_directory(&self, dir: &str, settings: &Settings) -> bool {
        let excluded = settings
            .norecursedirs
            .iter()
            .any(|pattern| path_surely_matches(pattern, dir));
        let virtualenv = !settings.addopts.collect_in_virtualenv
            && (self.tracked.contains(&join(dir, "pyvenv.cfg"))
                || self.tracked.contains(&join(dir, "conda-meta/history")));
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

    fn is_initial_test_directory(scope: &Scope, dir: &str) -> bool {
        fnmatch("test*", file_name(dir)) && scope.roots.iter().any(|root| root == parent(dir))
    }

    fn loads_conftest(&self, scope: &Scope, conftest: &str) -> bool {
        let dir = parent(conftest);
        scope.is_unparsed()
            || scope
                .roots
                .iter()
                .any(|root| root == dir || is_below(root, dir))
            || Self::is_initial_test_directory(scope, dir)
            || self.is_collected(scope, conftest)
    }

    /// Tells whether some full pytest run collects `path` as a test item file.
    /// A run from any ancestor directory uses one config for the whole session, and soll takes the union.
    pub fn is_test_file(&self, path: &str) -> bool {
        self.may_be_item_file(path) && self.collects_in(&self.scopes_of(path), path)
    }

    fn collects_in(&self, scopes: &[Scope], path: &str) -> bool {
        scopes.iter().any(|scope| self.collects(scope, path))
    }

    /// Returns a view that computes the scopes of each `sys_path_key` once.
    /// Use it to query many paths of one directory.
    pub fn with_scope_cache(&self) -> ScopeCache<'_> {
        ScopeCache {
            projects: self,
            scopes: RefCell::default(),
        }
    }

    fn may_be_item_file(&self, path: &str) -> bool {
        let mut configs = self.configs();
        configs.any(|config| {
            !config.parsed
                || variants_of(config)
                    .iter()
                    .any(|(_, settings)| self.is_item_file(path, settings, true))
        }) || self.is_item_file(path, &self.defaults, true)
    }

    fn is_item_file(&self, path: &str, settings: &Settings, initial: bool) -> bool {
        let is_python = path.ends_with(".py");
        let flake8_item = settings.addopts.flake8
            && settings
                .flake8_extensions
                .iter()
                .any(|extension| path.ends_with(extension.as_str()));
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
        let doctest_file = (initial && (path.ends_with(".txt") || path.ends_with(".rst")))
            || doctest_globs(settings).any(|glob| path_may_match(glob, path));
        python_file || checked || flake8_item || doctest_source || doctest_file
    }

    fn index_session_files(&self) -> HashMap<String, SessionFiles> {
        let scope_dirs: HashSet<&str> = std::iter::once("")
            .chain(self.config_dirs.iter().map(String::as_str))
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
            let session_dirs = directories_of(path)
                .into_iter()
                .chain(scopes.iter().map(|scope| scope.dir.clone()));
            for dir in session_dirs {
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
    /// Its session hooks can act on `path` from another directory. It includes the `conftest_chain`
    /// and the conftest.py of each `test*` directory below an initial path, even when norecursedirs skips it.
    pub fn session_conftests(&self, path: &str) -> Vec<String> {
        self.session_conftests_in(&self.scopes_of(path), path)
    }

    fn session_conftests_in(&self, scopes: &[Scope], path: &str) -> Vec<String> {
        let mut found: BTreeSet<String> = self.conftest_chain(path).into_iter().collect();
        for scope in scopes {
            if let Some(files) = self.session_files.get(&scope.dir) {
                found.extend(files.conftests.iter().cloned());
            }
        }
        found.into_iter().collect()
    }

    /// Returns the initial paths outside `dir` of each full run with a config file in `dir`.
    /// pytest gives a test file outside the rootdir a node id relative to the nearest initial path above it.
    pub fn initial_paths_outside(&self, dir: &str) -> BTreeSet<String> {
        self.outside_sessions
            .iter()
            .filter(|session| session.dir == dir)
            .flat_map(|session| session.roots.iter().cloned())
            .collect()
    }

    /// Returns the plugin modules named by `-p` in addopts and by pytest11 entry points.
    /// Pytest loads them for the whole session, so every test of the project depends on them.
    pub fn plugin_modules(&self) -> &[PluginModule] {
        &self.plugin_modules
    }

    /// Returns each manifest with `pytest11` declarations that soll does not resolve to modules.
    /// pytest loads such a plugin in every run of the environment, so each entry runs all its tests.
    pub fn unread_entry_points(&self) -> &[UnreadEntryPoints] {
        &self.unread_entry_points
    }

    /// Tells if a `--doctest-glob` collects `path` with a suffix whose doctest examples soll does not read.
    /// soll cannot see the imports of such a file, so each entry that collects it runs all its tests.
    pub fn is_unread_doctest_file(&self, path: &str) -> bool {
        self.unread_doctest_files.contains(path)
    }

    /// Returns the directories pytest can put on `sys.path` for a test at `path`.
    /// Prepend and append add the basedir of each loaded conftest and of each file collected in the session.
    /// Every mode adds the invocation directory of each session, because `python -m pytest` puts it on `sys.path`.
    pub fn sys_path_roots(&self, path: &str) -> Vec<String> {
        let mut roots: Vec<String> = Vec::new();
        for part in self.sys_path_parts(path) {
            match part {
                SysPathPart::Own(directories) => roots.extend(directories),
                SysPathPart::Session { basedirs, .. } => roots.extend(basedirs.iter().cloned()),
            }
        }
        let mut seen = HashSet::new();
        roots.retain(|root| seen.insert(root.clone()));
        roots.iter().map(|root| display_dir(root)).collect()
    }

    /// Returns the directories of `sys_path_roots` in parts, in the same order and without the removal of repeats.
    /// A session part is the same for each file of one session, so a caller can build it once.
    /// The root directory is the empty string in a part.
    pub fn sys_path_parts(&self, path: &str) -> Vec<SysPathPart<'_>> {
        let mut parts = Vec::new();
        for scope in self.scopes_of(path) {
            if scope.settings.addopts.import_mode != ImportMode::Importlib {
                let mut own = vec![self.basedir(path)];
                own.extend(
                    self.conftest_chain(path)
                        .iter()
                        .map(|conftest| self.basedir(conftest)),
                );
                parts.push(SysPathPart::Own(own));
                if let Some(files) = self.session_files.get(&scope.dir) {
                    parts.push(SysPathPart::Session {
                        directory: scope.dir.clone(),
                        basedirs: &files.basedirs,
                    });
                }
            }
            let mut own = vec![scope.invocation.clone()];
            own.extend(
                scope
                    .settings
                    .pythonpath
                    .iter()
                    .filter_map(|entry| join_normalized(&scope.dir, entry)),
            );
            parts.push(SysPathPart::Own(own));
        }
        parts
    }

    /// Returns the inputs of `sys_path_roots`: the directory of `path` and the outside sessions that reach it.
    /// Two paths with the same key get the same roots, so a caller can share one result between them.
    pub fn sys_path_key<'p>(&self, path: &'p str) -> (&'p str, Vec<usize>) {
        let reaching = self
            .outside_sessions
            .iter()
            .enumerate()
            .filter(|(_, session)| session.reaches(path))
            .map(|(index, _)| index)
            .collect();
        (parent(path), reaching)
    }

    fn basedir(&self, path: &str) -> String {
        let mut dir = parent(path);
        while !dir.is_empty() && self.tracked.contains(&join(dir, "__init__.py")) {
            dir = parent(dir);
        }
        dir.to_string()
    }

    /// Returns the tracked files named like a config file in the directory of `path`, each ancestor,
    /// and the config directory of each session that collects `path` from outside its own directory.
    /// It includes files that do not govern now, the option files that addopts names with `@`,
    /// and the config files of the checkers that addopts enables, such as `.flake8`.
    pub fn config_files(&self, path: &str) -> Vec<String> {
        self.config_files_in(&self.scopes_of(path), path)
    }

    fn config_files_in(&self, scopes: &[Scope], path: &str) -> Vec<String> {
        let mut dirs = directories_of(path);
        for scope in scopes {
            if !dirs.contains(&scope.dir) {
                dirs.push(scope.dir.clone());
            }
        }
        let checker_names: BTreeSet<&str> = dirs
            .iter()
            .filter_map(|dir| self.configs.get(dir))
            .flatten()
            .flat_map(|config| config.settings.addopts.checker_config_files())
            .collect();
        let mut files: Vec<String> = dirs
            .iter()
            .flat_map(|dir| {
                CONFIG_NAMES
                    .iter()
                    .copied()
                    .chain(checker_names.iter().copied())
                    .map(move |name| join(dir, name))
            })
            .filter(|config| self.tracked.contains(config))
            .collect();
        let option_files: BTreeSet<String> = dirs
            .iter()
            .filter_map(|dir| self.configs.get(dir))
            .flatten()
            .flat_map(|config| &config.settings.addopts.argument_files)
            .flat_map(|name| {
                dirs.iter()
                    .filter_map(move |dir| join_normalized(dir, name))
            })
            .filter(|file| self.tracked.contains(file))
            .collect();
        files.extend(option_files);
        files
    }
}

type ScopeKey = (String, Vec<usize>);

/// Answers the per-path queries of [`PytestProjects`] with the scopes of each `sys_path_key` computed once.
/// The scopes of a path depend only on its directory and on the outside sessions that reach it.
pub struct ScopeCache<'p> {
    projects: &'p PytestProjects,
    scopes: RefCell<HashMap<ScopeKey, Rc<[Scope<'p>]>>>,
}

impl<'p> ScopeCache<'p> {
    fn scopes_of(&self, path: &str) -> Rc<[Scope<'p>]> {
        let (directory, reaching) = self.projects.sys_path_key(path);
        let key = (directory.to_string(), reaching);
        if let Some(found) = self.scopes.borrow().get(&key) {
            return Rc::clone(found);
        }
        let found: Rc<[Scope<'p>]> = self.projects.scopes_of(path).into();
        self.scopes.borrow_mut().insert(key, Rc::clone(&found));
        found
    }

    /// Gives the same answer as [`PytestProjects::is_test_file`].
    pub fn is_test_file(&self, path: &str) -> bool {
        self.projects.may_be_item_file(path)
            && self.projects.collects_in(&self.scopes_of(path), path)
    }

    /// Gives the same answer as [`PytestProjects::session_conftests`].
    pub fn session_conftests(&self, path: &str) -> Vec<String> {
        self.projects
            .session_conftests_in(&self.scopes_of(path), path)
    }

    /// Gives the same answer as [`PytestProjects::config_files`].
    pub fn config_files(&self, path: &str) -> Vec<String> {
        self.projects.config_files_in(&self.scopes_of(path), path)
    }
}
