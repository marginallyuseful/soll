//! Python layout of a repository: the module index and the import roots.
//!
//! Both come from the tracked paths. The resolver in [`crate::python`] reads them.

use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::vfs::Vfs;

const SOURCE_SUFFIX: &str = ".py";
const COMPILED_SUFFIXES: [&str; 3] = [".pyx", ".so", ".pyd"];
const PROJECT_FILES: [&str; 4] = ["pyproject.toml", "setup.cfg", "setup.py", "hatch.toml"];

const ROOT_DIRECTORY_KEYS: [&[&str]; 3] = [
    &["tool", "maturin", "python-source"],
    &["tool", "uv", "build-backend", "module-root"],
    &["tool", "pdm", "build", "package-dir"],
];
const HATCH_TABLE: &[&str] = &["tool", "hatch"];
const HATCH_SOURCES_KEYS: [&[&str]; 2] = [
    &["build", "sources"],
    &["build", "targets", "wheel", "sources"],
];
const HATCH_FORCE_INCLUDE_KEYS: [&[&str]; 2] = [
    &["build", "force-include"],
    &["build", "targets", "wheel", "force-include"],
];
const HATCH_DEV_MODE_DIRECTORY_KEYS: [&[&str]; 2] = [
    &["build", "dev-mode-dirs"],
    &["build", "targets", "wheel", "dev-mode-dirs"],
];
const HATCH_PACKAGE_KEYS: [&[&str]; 2] = [
    &["build", "packages"],
    &["build", "targets", "wheel", "packages"],
];
const SETUPTOOLS_FIND_WHERE: &[&str] = &["tool", "setuptools", "packages", "find", "where"];
const SCIKIT_BUILD_WHEEL_PACKAGES: &[&str] = &["tool", "scikit-build", "wheel", "packages"];
const SCIKIT_BUILD_BACKEND: &str = "scikit_build_core.build";
const SCIKIT_BUILD_DEFAULT_DIRECTORY: &str = "python";
const BUILD_BACKENDS_THAT_SOLL_READS: [&str; 9] = [
    "setuptools.build_meta",
    "setuptools.build_meta:__legacy__",
    "poetry.core.masonry.api",
    "hatchling.build",
    "maturin",
    "uv_build",
    "pdm.backend",
    "scikit_build_core.build",
    "flit_core.buildapi",
];

/// A list of import roots with a hash set for membership tests.
///
/// Files that share the same roots share one group, so a lookup for one file does not copy them.
#[derive(Debug, Default)]
pub struct PythonRootGroup {
    roots: Vec<String>,
    members: FxHashSet<String>,
}

impl PythonRootGroup {
    /// Creates a group from root-relative directories. `""` is the repository root.
    pub fn new(roots: Vec<String>) -> Self {
        let members = roots.iter().cloned().collect();
        Self { roots, members }
    }
}

/// The import roots of one file: the groups that apply to it, in search order.
///
/// A directory can be in more than one group. The resolver treats the groups as one set of roots.
#[derive(Debug, Clone, Default)]
pub struct PythonRootSet {
    groups: Vec<Rc<PythonRootGroup>>,
}

impl PythonRootSet {
    /// Creates a root set from groups. Share each large group between the sets that need it.
    pub fn new(groups: Vec<Rc<PythonRootGroup>>) -> Self {
        Self { groups }
    }

    /// Tells if `directory` is one of the roots.
    pub fn contains(&self, directory: &str) -> bool {
        self.groups
            .iter()
            .any(|group| group.members.contains(directory))
    }

    /// Lists each root once, in the order of the first group that has it.
    /// A root is skipped when an earlier group has it, so no call copies the roots.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.groups
            .iter()
            .enumerate()
            .flat_map(|(position, group)| {
                let earlier = &self.groups[..position];
                group
                    .roots
                    .iter()
                    .map(String::as_str)
                    .filter(move |root| !earlier.iter().any(|other| other.members.contains(*root)))
            })
    }

    /// Gives the groups of the set, so a caller can add them to another set.
    pub fn into_groups(self) -> Vec<Rc<PythonRootGroup>> {
        self.groups
    }

    /// Tells if the set has no root.
    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(|group| group.roots.is_empty())
    }
}

impl From<Vec<String>> for PythonRootSet {
    fn from(roots: Vec<String>) -> Self {
        Self::new(vec![Rc::new(PythonRootGroup::new(roots))])
    }
}

/// The files and the directory that one module name has in one directory.
///
/// Python can load each of them for that name. The resolver returns each one.
#[derive(Debug, Default)]
pub(crate) struct ModuleCandidates {
    pub(crate) source: Option<String>,
    pub(crate) compiled: Vec<String>,
    pub(crate) directory: Option<String>,
}

impl ModuleCandidates {
    pub(crate) fn has_code(&self) -> bool {
        self.source.is_some() || !self.compiled.is_empty()
    }
}

/// Lookup table from a directory and a module name to the tracked candidates.
///
/// It has the `.py` files, the compiled modules (`.pyx`, `.so`, `.pyd`) and their directories.
/// The resolver reads it and does no file system access.
#[derive(Debug, Default)]
pub struct PythonModuleIndex {
    directories: FxHashMap<String, FxHashMap<String, ModuleCandidates>>,
    directories_with_name: FxHashMap<String, Vec<String>>,
}

impl PythonModuleIndex {
    /// Builds the index from root-relative paths with forward slashes.
    ///
    /// A path that is not a Python module is ignored, so the caller can pass each tracked path.
    pub fn build<I, S>(tracked: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut index = Self::default();
        for path in tracked {
            index.add(path.as_ref());
        }
        index
    }

    pub(crate) fn lookup(&self, directory: &str, name: &str) -> Option<&ModuleCandidates> {
        self.directories.get(directory)?.get(name)
    }

    pub(crate) fn directories_with(&self, name: &str) -> impl Iterator<Item = &str> {
        self.directories_with_name
            .get(name)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    pub(crate) fn module_names(&self, directory: &str) -> impl Iterator<Item = &str> {
        self.directories
            .get(directory)
            .into_iter()
            .flat_map(|modules| modules.keys().map(String::as_str))
    }

    fn add(&mut self, path: &str) {
        let (directory, file_name) = split_parent(path);
        if let Some(name) = file_name.strip_suffix(SOURCE_SUFFIX) {
            self.note_entry(directory, name);
            self.candidates(directory, name).source = Some(path.to_string());
        } else if is_compiled_module(file_name) {
            let name = module_name(file_name);
            self.note_entry(directory, name);
            self.candidates(directory, name)
                .compiled
                .push(path.to_string());
        } else {
            return;
        }
        self.add_directory_chain(directory);
    }

    fn add_directory_chain(&mut self, directory: &str) {
        let mut current = directory;
        while !current.is_empty() {
            let (parent, name) = split_parent(current);
            let candidates = self.candidates(parent, name);
            if candidates.directory.is_some() {
                return;
            }
            candidates.directory = Some(current.to_string());
            self.note_entry(parent, name);
            current = parent;
        }
    }

    fn note_entry(&mut self, directory: &str, name: &str) {
        self.directories_with_name
            .entry(name.to_string())
            .or_default()
            .push(directory.to_string());
    }

    fn candidates(&mut self, directory: &str, name: &str) -> &mut ModuleCandidates {
        self.directories
            .entry(directory.to_string())
            .or_default()
            .entry(name.to_string())
            .or_default()
    }
}

pub(crate) fn split_parent(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

pub(crate) fn module_name(file_name: &str) -> &str {
    file_name.split('.').next().unwrap_or(file_name)
}

fn is_python_module(file_name: &str) -> bool {
    file_name.ends_with(SOURCE_SUFFIX) || is_compiled_module(file_name)
}

fn is_compiled_module(file_name: &str) -> bool {
    COMPILED_SUFFIXES
        .iter()
        .any(|suffix| file_name.ends_with(suffix))
}

/// The directories that can be on `sys.path` at run time, in a stable order.
///
/// The repository root is first. soll cannot see the real `sys.path`, so the list has each
/// plausible root.
#[derive(Debug)]
pub struct PythonRoots {
    pub roots: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

impl PythonRoots {
    /// Finds the roots from the project files in `tracked` and adds `extra_roots` from the caller.
    ///
    /// It reads `pyproject.toml`, `setup.cfg` and `setup.py` below `repository_root` through `vfs`.
    /// A layout that soll cannot follow gets a diagnostic.
    pub fn discover<T, E>(
        repository_root: &Path,
        tracked: &[T],
        vfs: &dyn Vfs,
        extra_roots: &[E],
    ) -> Self
    where
        T: AsRef<str>,
        E: AsRef<str>,
    {
        let mut project_files: Vec<&str> = tracked
            .iter()
            .map(AsRef::as_ref)
            .filter(|path| PROJECT_FILES.contains(&split_parent(path).1))
            .collect();
        project_files.sort_unstable();

        let mut discovery = RootDiscovery {
            repository_root,
            vfs,
            directories: directories_of(tracked.iter().map(AsRef::as_ref)),
            module_directories: directories_of(
                tracked
                    .iter()
                    .map(AsRef::as_ref)
                    .filter(|path| is_python_module(split_parent(path).1)),
            ),
            roots: Vec::new(),
            listed: FxHashSet::default(),
            diagnostics: Vec::new(),
        };
        discovery.add_root(String::new());
        for project_file in project_files {
            discovery.visit_project_file(project_file);
        }
        for extra_root in extra_roots {
            discovery.add_directory("", extra_root.as_ref());
        }
        Self {
            roots: discovery.roots,
            diagnostics: discovery.diagnostics,
        }
    }
}

struct RootDiscovery<'a> {
    repository_root: &'a Path,
    vfs: &'a dyn Vfs,
    directories: BTreeSet<String>,
    module_directories: BTreeSet<String>,
    roots: Vec<String>,
    listed: FxHashSet<String>,
    diagnostics: Vec<Diagnostic>,
}

impl RootDiscovery<'_> {
    fn visit_project_file(&mut self, project_file: &str) {
        let (project, file_name) = split_parent(project_file);
        self.add_project(project.to_string());
        let content = match self
            .vfs
            .read_to_string(&self.repository_root.join(project_file))
        {
            Ok(content) => content,
            Err(error) => {
                self.report(
                    ErrorCode::IoError,
                    project_file,
                    format!("soll cannot read the project file: {error}"),
                );
                return;
            }
        };
        match file_name {
            "pyproject.toml" => {
                if let Some(manifest) = self.parse_toml(project_file, &content) {
                    self.visit_pyproject(project, project_file, &manifest);
                }
            }
            "hatch.toml" => {
                if let Some(hatch) = self.parse_toml(project_file, &content) {
                    self.visit_hatch(project, project_file, &hatch);
                }
            }
            "setup.cfg" => {
                for (package, directory) in setup_cfg_package_dir(&content) {
                    self.add_package_directory(project, project_file, package, directory);
                }
                for directory in setup_cfg_find_where(&content) {
                    self.add_directory(project, directory);
                }
            }
            _ => self.visit_setup_py(project_file, &content),
        }
    }

    fn parse_toml(&mut self, project_file: &str, content: &str) -> Option<toml::Table> {
        match content.parse::<toml::Table>() {
            Ok(table) => Some(table),
            Err(error) => {
                self.report(
                    ErrorCode::WorkspaceDiscoveryFailed,
                    project_file,
                    format!("soll cannot parse the project file: {error}"),
                );
                None
            }
        }
    }

    fn visit_pyproject(&mut self, project: &str, project_file: &str, manifest: &toml::Table) {
        for (package, directory) in
            string_entries_at(manifest, &["tool", "setuptools", "package-dir"])
        {
            self.add_package_directory(project, project_file, package, directory);
        }

        for key in ROOT_DIRECTORY_KEYS {
            if let Some(directory) = string_at(manifest, key) {
                self.add_directory(project, directory);
            }
        }
        for directory in strings_at(manifest, SETUPTOOLS_FIND_WHERE) {
            self.add_directory(project, directory);
        }

        if let Some(hatch) = table_at(manifest, HATCH_TABLE) {
            self.visit_hatch(project, project_file, hatch);
        }

        for package in values_at(manifest, &["tool", "poetry", "packages"]) {
            self.visit_poetry_package(project, project_file, package);
        }

        for package in strings_at(manifest, SCIKIT_BUILD_WHEEL_PACKAGES) {
            self.add_parent_of_package_path(project, package);
        }
        for (package, directory) in string_entries_at(manifest, SCIKIT_BUILD_WHEEL_PACKAGES) {
            self.add_package_directory(project, project_file, package, directory);
        }

        for pattern in strings_at(manifest, &["tool", "uv", "workspace", "members"]) {
            self.add_workspace_members(project, project_file, pattern);
        }

        let backend = string_at(manifest, &["build-system", "build-backend"]);
        if backend == Some(SCIKIT_BUILD_BACKEND)
            && value_at(manifest, SCIKIT_BUILD_WHEEL_PACKAGES).is_none()
        {
            self.add_subdirectory(project, SCIKIT_BUILD_DEFAULT_DIRECTORY);
        }
        if let Some(backend) = backend.filter(|name| !BUILD_BACKENDS_THAT_SOLL_READS.contains(name))
        {
            self.report(
                ErrorCode::WorkspaceDiscoveryFailed,
                project_file,
                format!(
                    "the build backend `{backend}` is not one that soll reads. \
                     Give the source directories to soll as extra roots."
                ),
            );
        }
    }

    fn visit_hatch(&mut self, project: &str, project_file: &str, hatch: &toml::Table) {
        for key in HATCH_DEV_MODE_DIRECTORY_KEYS
            .into_iter()
            .chain(HATCH_SOURCES_KEYS)
        {
            for directory in strings_at(hatch, key) {
                self.add_directory(project, directory);
            }
        }
        for key in HATCH_SOURCES_KEYS {
            for (directory, prefix) in string_entries_at(hatch, key) {
                self.add_prefixed_path(project, project_file, prefix, directory);
            }
        }
        for key in HATCH_FORCE_INCLUDE_KEYS {
            for (source, target) in string_entries_at(hatch, key) {
                self.add_forced_path(project, project_file, target, source);
            }
        }
        for key in HATCH_PACKAGE_KEYS {
            for package in strings_at(hatch, key) {
                self.add_parent_of_package_path(project, package);
            }
        }
    }

    fn visit_poetry_package(&mut self, project: &str, project_file: &str, package: &toml::Value) {
        let from = package.get("from").and_then(toml::Value::as_str);
        let include = package.get("include").and_then(toml::Value::as_str);
        let to = package.get("to").and_then(toml::Value::as_str);
        if let Some(directory) = from {
            self.add_directory(project, directory);
        }
        if let (Some(include), Some(to)) = (include, to) {
            let directory = format!("{}/{include}", from.unwrap_or_default());
            self.add_prefixed_path(
                project,
                project_file,
                &format!("{to}/{include}"),
                &directory,
            );
        }
    }

    fn add_parent_of_package_path(&mut self, project: &str, package: &str) {
        if let Some(package_directory) = join(project, package) {
            self.add_root(split_parent(&package_directory).0.to_string());
        }
    }

    fn visit_setup_py(&mut self, project_file: &str, content: &str) {
        if content.contains("package_dir") {
            self.report(
                ErrorCode::WorkspaceDiscoveryFailed,
                project_file,
                "setup.py sets package_dir. soll does not run setup.py. \
                 Give the source directories to soll as extra roots."
                    .to_string(),
            );
        }
    }

    fn add_package_directory(
        &mut self,
        project: &str,
        project_file: &str,
        package: &str,
        directory: &str,
    ) {
        let Some(package_directory) = join(project, directory) else {
            return;
        };
        match root_of_package_directory(package, &package_directory) {
            Some(root) => self.add_root(root),
            None => self.report(
                ErrorCode::WorkspaceDiscoveryFailed,
                project_file,
                format!(
                    "the project file maps the package `{package}` to the directory `{directory}`. \
                     soll cannot follow a package directory that has a different name."
                ),
            ),
        }
    }

    fn add_forced_path(&mut self, project: &str, project_file: &str, target: &str, source: &str) {
        if let (Some(source_module), Some(target_module)) = (
            source.strip_suffix(SOURCE_SUFFIX),
            target.strip_suffix(SOURCE_SUFFIX),
        ) {
            self.add_prefixed_path(project, project_file, target_module, source_module);
        } else if join(project, source).is_some_and(|path| self.module_directories.contains(&path))
        {
            self.add_prefixed_path(project, project_file, target, source);
        }
    }

    fn add_prefixed_path(
        &mut self,
        project: &str,
        project_file: &str,
        prefix: &str,
        directory: &str,
    ) {
        if let Some(prefix) = join("", prefix) {
            self.add_package_directory(project, project_file, &prefix, directory);
        }
    }

    fn add_workspace_members(&mut self, project: &str, project_file: &str, pattern: &str) {
        let matcher =
            match glob::Pattern::new(pattern.trim_start_matches("./").trim_end_matches('/')) {
                Ok(matcher) => matcher,
                Err(error) => {
                    self.report(
                        ErrorCode::WorkspaceDiscoveryFailed,
                        project_file,
                        format!(
                            "soll cannot read the workspace member pattern `{pattern}`: {error}"
                        ),
                    );
                    return;
                }
            };
        let members: Vec<String> = self
            .directories
            .iter()
            .filter(|directory| {
                relative_to(directory, project)
                    .is_some_and(|relative| matcher.matches_with(relative, MEMBER_MATCH))
            })
            .cloned()
            .collect();
        for member in members {
            self.add_project(member);
        }
    }

    fn add_project(&mut self, project: String) {
        self.add_root(project.clone());
        self.add_subdirectory(&project, "src");
    }

    fn add_subdirectory(&mut self, base: &str, name: &str) {
        if let Some(directory) = join(base, name).filter(|path| self.directories.contains(path)) {
            self.add_root(directory);
        }
    }

    fn add_directory(&mut self, base: &str, relative: &str) {
        if let Some(root) = join(base, relative) {
            self.add_root(root);
        }
    }

    fn add_root(&mut self, root: String) {
        if self.listed.insert(root.clone()) {
            self.roots.push(root);
        }
    }

    fn report(&mut self, code: ErrorCode, project_file: &str, message: String) {
        self.diagnostics
            .push(Diagnostic::new(code, message).with_file(project_file));
    }
}

const MEMBER_MATCH: glob::MatchOptions = glob::MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

fn directories_of<'p>(paths: impl Iterator<Item = &'p str>) -> BTreeSet<String> {
    let mut directories = BTreeSet::new();
    for path in paths {
        let mut current = split_parent(path).0;
        while !current.is_empty() && !directories.contains(current) {
            directories.insert(current.to_string());
            current = split_parent(current).0;
        }
    }
    directories
}

fn join(base: &str, relative: &str) -> Option<String> {
    let mut segments: Vec<&str> = base
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    Some(segments.join("/"))
}

fn relative_to<'p>(path: &'p str, base: &str) -> Option<&'p str> {
    if base.is_empty() {
        return Some(path);
    }
    path.strip_prefix(base)?.strip_prefix('/')
}

fn root_of_package_directory(package: &str, directory: &str) -> Option<String> {
    if package.is_empty() {
        return Some(directory.to_string());
    }
    let package_path = package.replace('.', "/");
    if directory == package_path {
        return Some(String::new());
    }
    let root = directory.strip_suffix(&package_path)?.strip_suffix('/')?;
    Some(root.to_string())
}

fn table_at<'t>(manifest: &'t toml::Table, path: &[&str]) -> Option<&'t toml::Table> {
    path.iter()
        .try_fold(manifest, |table, key| table.get(*key)?.as_table())
}

fn value_at<'t>(manifest: &'t toml::Table, path: &[&str]) -> Option<&'t toml::Value> {
    let (key, parents) = path.split_last()?;
    table_at(manifest, parents)?.get(*key)
}

fn string_at<'t>(manifest: &'t toml::Table, path: &[&str]) -> Option<&'t str> {
    value_at(manifest, path)?.as_str()
}

fn values_at<'t>(manifest: &'t toml::Table, path: &[&str]) -> &'t [toml::Value] {
    value_at(manifest, path)
        .and_then(toml::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn string_entries_at<'t>(manifest: &'t toml::Table, path: &[&str]) -> Vec<(&'t str, &'t str)> {
    let mut entries: Vec<(&str, &str)> = table_at(manifest, path)
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| Some((key.as_str(), value.as_str()?)))
        .collect();
    entries.sort_unstable();
    entries
}

fn strings_at<'t>(manifest: &'t toml::Table, path: &[&str]) -> impl Iterator<Item = &'t str> {
    values_at(manifest, path)
        .iter()
        .filter_map(toml::Value::as_str)
}

fn setup_cfg_package_dir(content: &str) -> Vec<(&str, &str)> {
    setup_cfg_values(content, "options", "package_dir")
        .into_iter()
        .flat_map(|value| value.split(','))
        .filter_map(|entry| entry.split_once('='))
        .map(|(package, directory)| (package.trim(), directory.trim()))
        .collect()
}

fn setup_cfg_find_where(content: &str) -> Vec<&str> {
    setup_cfg_values(content, "options.packages.find", "where")
        .into_iter()
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|directory| !directory.is_empty())
        .collect()
}

fn setup_cfg_values<'c>(content: &'c str, section: &str, key: &str) -> Vec<&'c str> {
    let mut in_section = false;
    let mut open_key: Option<OpenKey> = None;
    let mut values = Vec::new();
    for line in content.lines() {
        let text = line.trim();
        if text.is_empty() || text.starts_with(['#', ';']) {
            continue;
        }
        let indentation = line.chars().take_while(|c| c.is_whitespace()).count();
        if let Some(open) = &open_key {
            if indentation > open.indentation {
                if open.is_wanted {
                    values.push(text);
                }
                continue;
            }
        }
        open_key = None;
        if let Some(name) = text.strip_prefix('[') {
            in_section = name.trim_end_matches(']').trim() == section;
        } else if let Some((name, value)) = text.split_once(['=', ':']) {
            let is_wanted = in_section && name.trim().replace('-', "_").to_lowercase() == key;
            if is_wanted {
                values.push(value.trim());
            }
            open_key = Some(OpenKey {
                indentation,
                is_wanted,
            });
        }
    }
    values
}

struct OpenKey {
    indentation: usize,
    is_wanted: bool,
}
