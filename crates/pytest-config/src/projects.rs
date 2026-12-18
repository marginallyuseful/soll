use crate::addopts::ImportMode;
use crate::config::{
    entry_point_modules, load, setup_cfg_entry_point_modules, ConfigFile, ConfigKind, Diagnostic,
    CONFIG_NAMES,
};
use crate::fnmatch::{fnmatch, path_matches};
use crate::paths::{directories_of, display_dir, file_name, join, join_normalized, parent};
use crate::settings::Settings;
use soll_core::vfs::Vfs;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use toml::Table;

const DEFAULT_DOCTEST_GLOB: &str = "test*.txt";

/// A module that pytest loads for the whole session, and the file that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginModule {
    pub module: String,
    pub declared_in: String,
}

/// The pytest configuration of a repository, read once from the tracked files.
/// Query it per path. Soll uses it to add the edges that no import statement names.
pub struct PytestProjects {
    configs: BTreeMap<String, ConfigFile>,
    tracked: HashSet<String>,
    plugin_modules: Vec<PluginModule>,
    doctest_skipped: HashSet<String>,
    defaults: Settings,
    diagnostics: Vec<Diagnostic>,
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

fn config_in_directory(
    vfs: &dyn Vfs,
    root: &Path,
    dir: &str,
    tracked: &HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ConfigFile> {
    let mut root_only = None;
    for name in CONFIG_NAMES {
        let path = join(dir, name);
        if !tracked.contains(&path) {
            continue;
        }
        let text = read(vfs, root, &path, diagnostics);
        match load(dir, name, &text, diagnostics) {
            Some(config) if config.kind == ConfigKind::RootOnly => root_only = Some(config),
            Some(config) => return Some(config),
            None => {}
        }
    }
    root_only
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
            if let Some(config) =
                config_in_directory(vfs, root, dir, &tracked_set, &mut diagnostics)
            {
                configs.insert(dir.to_string(), config);
            }
        }

        let mut plugin_modules: Vec<PluginModule> = configs
            .values()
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

        PytestProjects {
            configs,
            tracked: tracked_set,
            plugin_modules,
            doctest_skipped,
            defaults: Settings::default(),
            diagnostics,
        }
    }

    /// Returns the problems found while reading, such as config files that do not parse.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns every config file found, ordered by directory.
    pub fn configs(&self) -> impl Iterator<Item = &ConfigFile> {
        self.configs.values()
    }

    /// Returns the config file that governs `path`: the nearest ancestor directory with a config.
    /// A `pyproject.toml` without a pytest table counts only when no real config exists above.
    pub fn config_for(&self, path: &str) -> Option<&ConfigFile> {
        let dirs = directories_of(path);
        let nearest = |wanted: fn(&ConfigFile) -> bool| {
            dirs.iter()
                .rev()
                .filter_map(|dir| self.configs.get(dir))
                .find(|config| wanted(config))
        };
        nearest(|config| config.kind != ConfigKind::RootOnly)
            .or_else(|| nearest(|config| config.kind == ConfigKind::RootOnly))
    }

    fn scope_of(&self, path: &str) -> (&str, &Settings) {
        match self.config_for(path) {
            Some(config) => (config.dir.as_str(), &config.settings),
            None => ("", &self.defaults),
        }
    }

    /// Tells whether a full pytest run from the rootdir would collect `path` as a test item file.
    /// It follows python_files, norecursedirs, testpaths, doctest options and checker plugins.
    pub fn is_test_file(&self, path: &str) -> bool {
        let (dir, settings) = self.scope_of(path);
        self.is_collected_directory(path, dir, settings)
            && is_inside_testpaths(path, dir, settings)
            && self.is_item_file(path, settings)
    }

    fn is_collected_directory(&self, path: &str, config_dir: &str, settings: &Settings) -> bool {
        directories_of(path)
            .iter()
            .filter(|dir| dir.len() > config_dir.len() && dir.starts_with(config_dir))
            .all(|dir| {
                let excluded = settings
                    .norecursedirs
                    .iter()
                    .any(|pattern| path_matches(pattern, dir));
                let virtualenv = self.tracked.contains(&join(dir, "pyvenv.cfg"))
                    || self.tracked.contains(&join(dir, "conda-meta/history"));
                !excluded && !virtualenv
            })
    }

    fn is_item_file(&self, path: &str, settings: &Settings) -> bool {
        let is_python = path.ends_with(".py");
        let python_file = is_python
            && settings
                .python_files
                .iter()
                .any(|pattern| path_matches(pattern, path));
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
        let doctest_file = globs.iter().any(|glob| path_matches(glob, path));
        python_file || checked || doctest_source || doctest_file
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

    /// Returns the conftest.py files that a full pytest run loads for the session of `path`.
    pub fn session_conftests(&self, path: &str) -> Vec<String> {
        self.conftest_chain(path)
    }

    /// Returns the plugin modules named by `-p` in addopts and by pytest11 entry points.
    /// Pytest loads them for the whole session, so every test of the project depends on them.
    pub fn plugin_modules(&self) -> &[PluginModule] {
        &self.plugin_modules
    }

    /// Returns the directories pytest puts on `sys.path` for a test at `path`.
    /// Prepend and append add the basedir of the file; every mode adds `pythonpath` entries.
    pub fn sys_path_roots(&self, path: &str) -> Vec<String> {
        let (dir, settings) = self.scope_of(path);
        let mut roots = Vec::new();
        if settings.addopts.import_mode != ImportMode::Importlib {
            roots.push(display_dir(&self.basedir(path)));
        }
        for entry in &settings.pythonpath {
            if let Some(root) = join_normalized(dir, entry) {
                roots.push(display_dir(&root));
            }
        }
        let mut seen = HashSet::new();
        roots.retain(|root| seen.insert(root.clone()));
        roots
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

fn is_inside_testpaths(path: &str, config_dir: &str, settings: &Settings) -> bool {
    if settings.testpaths.is_empty() {
        return true;
    }
    let segments: Vec<&str> = path.split('/').collect();
    settings.testpaths.iter().any(|entry| {
        let Some(base) = join_normalized(config_dir, entry) else {
            return false;
        };
        let wanted: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
        wanted.len() < segments.len()
            && wanted
                .iter()
                .zip(&segments)
                .all(|(pattern, segment)| fnmatch(pattern, segment))
    })
}
