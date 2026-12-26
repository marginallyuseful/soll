use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use oxc_resolver::{
    FileMetadata, FileSystem, FileSystemOs, ResolveError, ResolveOptions, ResolverGeneric,
    TsconfigDiscovery, TsconfigOptions, TsconfigReferences,
};
use rustc_hash::FxHashSet;
use soll_core::workspace::WorkspaceTopology;

/// The result of one replayed TypeScript resolution.
///
/// `NotFound` means TypeScript finds no file. `Error` means the replay could
/// not run, for example because of a malformed `package.json`. The two differ
/// so that a broken manifest is reported and does not look like a missing
/// package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayOutcome {
    /// A file inside the repository, outside `node_modules`.
    File(PathBuf),
    /// A file below a `node_modules` directory or outside the repository.
    NodeModules,
    /// TypeScript resolves the specifier to no file.
    NotFound,
    /// The replay failed with the given reason.
    Error {
        kind: ReplayErrorKind,
        reason: String,
    },
}

/// The `compilerOptions.rootDirs` of the configuration that governs a file.
///
/// `dirs` are repository-relative folders, empty for the repository root.
/// `determined` is false when the governing configuration cannot be read in
/// full: it fails to parse, an `extends` or `references` target does not load,
/// or a root directory lies outside the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootDirs {
    pub dirs: Vec<String>,
    pub determined: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayErrorKind {
    Manifest,
    Config,
    Io,
    Unresolvable,
}

pub fn error_kind(error: &ResolveError) -> ReplayErrorKind {
    match error {
        ResolveError::Json(_)
        | ResolveError::InvalidModuleSpecifier(..)
        | ResolveError::InvalidPackageTarget(..)
        | ResolveError::InvalidPackageConfig(_)
        | ResolveError::InvalidPackageConfigDefault(_)
        | ResolveError::InvalidPackageConfigDirectory(_) => ReplayErrorKind::Manifest,
        ResolveError::TsconfigNotFound(_)
        | ResolveError::TsconfigSelfReference(_)
        | ResolveError::TsconfigCircularExtend(_)
        | ResolveError::TsconfigLoadFailed { .. } => ReplayErrorKind::Config,
        ResolveError::IOError(_) => ReplayErrorKind::Io,
        _ => ReplayErrorKind::Unresolvable,
    }
}

fn is_nothing_found(error: &ResolveError) -> bool {
    matches!(
        error,
        ResolveError::NotFound(_)
            | ResolveError::MatchedAliasNotFound(..)
            | ResolveError::Ignored(_)
            | ResolveError::ExtensionAlias(..)
            | ResolveError::PackagePathNotExported { .. }
            | ResolveError::PackageImportNotDefined(..)
    )
}

/// The files of a repository as the build sees them.
///
/// The replay checks existence against this set and not against the working
/// tree. A graph built for a discovery snapshot then resolves only to files
/// that have a node. The content of `package.json`, `tsconfig*.json` and
/// `jsconfig*.json` files is read through the caller when the snapshot is
/// built. Other files below the root are read from disk on demand.
#[derive(Debug, Default)]
pub struct RepoSnapshot {
    files: HashSet<PathBuf>,
    dirs: HashSet<PathBuf>,
    contents: HashMap<PathBuf, String>,
    listed: Option<Listed>,
}

#[derive(Debug)]
struct Listed {
    root: PathBuf,
    files: Arc<FxHashSet<String>>,
    dirs: OnceLock<FxHashSet<String>>,
}

impl Listed {
    fn has_dir(&self, relative: &str) -> bool {
        relative.is_empty()
            || self
                .dirs
                .get_or_init(|| parent_folders(&self.files))
                .contains(relative)
    }
}

fn parent_folders(files: &FxHashSet<String>) -> FxHashSet<String> {
    let mut dirs = FxHashSet::default();
    for file in files {
        for (end, _) in file.rmatch_indices('/') {
            if dirs.contains(&file[..end]) {
                break;
            }
            dirs.insert(file[..end].to_owned());
        }
    }
    dirs
}

fn is_config_name(name: &str) -> bool {
    name == "package.json"
        || (name.ends_with(".json")
            && (name.starts_with("tsconfig") || name.starts_with("jsconfig")))
}

impl RepoSnapshot {
    /// Builds a snapshot from root-relative file paths.
    ///
    /// `read` returns the content of a configuration file by absolute path.
    pub fn new<'a>(
        root: &Path,
        relative_files: impl IntoIterator<Item = &'a str>,
        read: impl Fn(&Path) -> io::Result<String>,
    ) -> Self {
        let mut snapshot = Self::default();
        snapshot.dirs.insert(root.to_path_buf());
        for relative in relative_files {
            let path = root.join(relative);
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_config_name)
            {
                if let Ok(content) = read(&path) {
                    snapshot.contents.insert(path.clone(), content);
                }
            }
            let mut parent = path.parent();
            while let Some(dir) = parent.filter(|dir| dir.starts_with(root)) {
                if !snapshot.dirs.insert(dir.to_path_buf()) {
                    break;
                }
                parent = dir.parent();
            }
            snapshot.files.insert(path);
        }
        snapshot
    }

    pub fn listed(root: &Path, files: Arc<FxHashSet<String>>) -> Self {
        Self {
            listed: Some(Listed {
                root: root.to_path_buf(),
                files,
                dirs: OnceLock::new(),
            }),
            ..Self::default()
        }
    }

    fn is_file(&self, path: &Path) -> bool {
        match &self.listed {
            Some(listed) => path
                .strip_prefix(&listed.root)
                .ok()
                .and_then(Path::to_str)
                .is_some_and(|relative| listed.files.contains(relative)),
            None => self.files.contains(path),
        }
    }

    fn is_dir(&self, path: &Path) -> bool {
        match &self.listed {
            Some(listed) => path
                .strip_prefix(&listed.root)
                .ok()
                .and_then(Path::to_str)
                .is_some_and(|relative| listed.has_dir(relative)),
            None => self.dirs.contains(path),
        }
    }
}

/// Replays `ts.resolveModuleName` for a repository with `oxc_resolver`.
///
/// The resolver uses bundler resolution (`resolve_dts`) and reads the
/// effective `tsconfig.json` of each importing file: `extends`, `paths`,
/// `baseUrl` and `customConditions`. Workspace packages resolve through a
/// [`WorkspaceOverlayFs`], so a checkout without installed links behaves like
/// one with links. One instance serves a whole build and caches the parsed
/// configuration files.
pub struct TsReplay {
    resolver: ResolverGeneric<WorkspaceOverlayFs>,
    root_config_resolver: ResolverGeneric<WorkspaceOverlayFs>,
    root: PathBuf,
    links: HashMap<PathBuf, PathBuf>,
}

impl std::fmt::Debug for TsReplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TsReplay")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

/// A file system that shows workspace packages as `node_modules` links.
///
/// A package manager links each workspace package into `node_modules`. A
/// checkout that has not run an install has no links, and TypeScript would
/// fail to resolve workspace imports there. The overlay adds the links in
/// memory and leaves the disk unchanged. The rules:
///
/// - `node_modules/<name>` is a symlink to the package directory when that
///   directory exists. A package whose directory is missing gets no link.
/// - `node_modules` and the scope directory of a scoped package exist as
///   directories when no real directory is there.
/// - A path below a link reads from the package directory when the real path
///   does not exist.
struct WorkspaceOverlayFs {
    os: FileSystemOs,
    modules_dir: PathBuf,
    links: HashMap<PathBuf, PathBuf>,
    dirs: HashSet<PathBuf>,
    root: PathBuf,
    snapshot: Arc<RepoSnapshot>,
}

impl WorkspaceOverlayFs {
    fn new(root: &Path, topology: &WorkspaceTopology, snapshot: Arc<RepoSnapshot>) -> Self {
        let modules_dir = root.join("node_modules");
        let mut links = HashMap::new();
        let mut dirs = HashSet::new();
        dirs.insert(modules_dir.clone());
        for package in topology.packages() {
            let target = if package.path.is_absolute() {
                package.path.clone()
            } else {
                root.join(&package.path)
            };
            let Ok(target) = target.canonicalize() else {
                continue;
            };
            let link = modules_dir.join(&package.name);
            if let Some(scope) = link.parent() {
                if scope != modules_dir {
                    dirs.insert(scope.to_path_buf());
                }
            }
            links.insert(link, target);
        }
        Self {
            os: FileSystemOs::new(),
            modules_dir,
            links,
            dirs,
            root: root.to_path_buf(),
            snapshot,
        }
    }

    fn in_repo(&self, path: &Path) -> bool {
        path.strip_prefix(&self.root).is_ok_and(|rest| {
            !rest
                .components()
                .any(|c| c.as_os_str() == std::ffi::OsStr::new("node_modules"))
        })
    }

    fn raw_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        if !self.in_repo(path) {
            return self.os.metadata(path);
        }
        if self.snapshot.is_file(path) {
            Ok(FileMetadata::new(true, false, false))
        } else if self.snapshot.is_dir(path) {
            Ok(FileMetadata::new(false, true, false))
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    fn raw_read_to_string(&self, path: &Path) -> io::Result<String> {
        if !self.in_repo(path) {
            return self.os.read_to_string(path);
        }
        if let Some(content) = self.snapshot.contents.get(path) {
            return Ok(content.clone());
        }
        if self.snapshot.is_file(path) {
            self.os.read_to_string(path)
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    fn raw_canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        if !self.in_repo(path) {
            return self.os.canonicalize(path);
        }
        self.raw_metadata(path).map(|_| path.to_path_buf())
    }

    fn link_target(&self, path: &Path) -> Option<&PathBuf> {
        if !path.starts_with(&self.modules_dir) {
            return None;
        }
        self.links.get(path)
    }

    fn mapped(&self, path: &Path) -> Option<PathBuf> {
        if !path.starts_with(&self.modules_dir) {
            return None;
        }
        self.links.iter().find_map(|(link, target)| {
            path.strip_prefix(link)
                .ok()
                .filter(|rest| !rest.as_os_str().is_empty())
                .map(|rest| target.join(rest))
        })
    }

    fn is_virtual_dir(&self, path: &Path) -> bool {
        path.starts_with(&self.modules_dir) && self.dirs.contains(path)
    }
}

impl FileSystem for WorkspaceOverlayFs {
    fn new() -> Self {
        Self {
            os: FileSystemOs::new(),
            modules_dir: PathBuf::new(),
            links: HashMap::new(),
            dirs: HashSet::new(),
            root: PathBuf::new(),
            snapshot: Arc::default(),
        }
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.raw_read_to_string(path)
            .map(String::into_bytes)
            .or_else(|e| match self.mapped(path) {
                Some(real) => self.raw_read_to_string(&real).map(String::into_bytes),
                None => Err(e),
            })
    }

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.raw_read_to_string(path)
            .or_else(|e| match self.mapped(path) {
                Some(real) => self.raw_read_to_string(&real),
                None => Err(e),
            })
    }

    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        self.raw_metadata(path).or_else(|e| {
            if let Some(target) = self.link_target(path) {
                return self.raw_metadata(target);
            }
            if self.is_virtual_dir(path) {
                return Ok(FileMetadata::new(false, true, false));
            }
            match self.mapped(path) {
                Some(real) => self.raw_metadata(&real),
                None => Err(e),
            }
        })
    }

    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        let first = if self.in_repo(path) {
            self.raw_metadata(path)
        } else {
            self.os.symlink_metadata(path)
        };
        first.or_else(|e| {
            if self.link_target(path).is_some() {
                return Ok(FileMetadata::new(false, true, true));
            }
            if self.is_virtual_dir(path) {
                return Ok(FileMetadata::new(false, true, false));
            }
            match self.mapped(path) {
                Some(real) => self.raw_metadata(&real),
                None => Err(e),
            }
        })
    }

    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError> {
        match self.os.read_link(path) {
            Ok(target) => Ok(target),
            Err(e) => match self.link_target(path) {
                Some(target) => Ok(target.clone()),
                None => Err(e),
            },
        }
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.raw_canonicalize(path).or_else(|e| {
            if let Some(target) = self.link_target(path) {
                return self.raw_canonicalize(target);
            }
            match self.mapped(path) {
                Some(real) => self.raw_canonicalize(&real),
                None => Err(e),
            }
        })
    }
}

impl TsReplay {
    /// Builds a replay for the repository at `root`.
    ///
    /// The `snapshot` must be built from the same canonical root.
    pub fn new(
        root: &Path,
        topology: &WorkspaceTopology,
        snapshot: Arc<RepoSnapshot>,
    ) -> Option<Self> {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let options = ResolveOptions {
            tsconfig: Some(TsconfigDiscovery::Auto),
            condition_names: vec!["import".to_string()],
            symlinks: true,
            ..ResolveOptions::default()
        };
        let root_config_options = ResolveOptions {
            tsconfig: Some(TsconfigDiscovery::Manual(TsconfigOptions {
                config_file: root.join("tsconfig.json"),
                references: TsconfigReferences::Disabled,
            })),
            ..options.clone()
        };
        let overlay = WorkspaceOverlayFs::new(&root, topology, snapshot);
        let links = overlay.links.clone();
        let resolver = ResolverGeneric::new_with_file_system(overlay, options);
        Some(Self {
            root_config_resolver: resolver.clone_with_options(root_config_options),
            resolver,
            root,
            links,
        })
    }

    /// Every file that `tsconfig` reads through `extends` and `references`.
    pub fn tsconfig_inputs(&self, tsconfig: &Path) -> Vec<PathBuf> {
        let Ok(config) = self.resolver.resolve_tsconfig(tsconfig) else {
            return Vec::new();
        };
        let mut inputs = Vec::new();
        let mut seen = HashSet::new();
        let mut pending = vec![config.as_ref()];
        while let Some(config) = pending.pop() {
            inputs.extend(
                config
                    .extended_paths()
                    .iter()
                    .map(|path| self.on_disk(path)),
            );
            for reference in &config.references_resolved {
                if seen.insert(reference.path()) {
                    inputs.push(self.on_disk(reference.path()));
                    pending.push(reference);
                }
            }
        }
        inputs
    }

    /// Every file that `tsconfig` extends, directly or through a chain.
    ///
    /// The `extends` value can be a relative path, a package name with or
    /// without a subpath and `.json` extension, or an array. A package name
    /// resolves through `node_modules` and the workspace links, honouring the
    /// `exports` field of the package.
    pub fn extended_configs(&self, tsconfig: &Path) -> Vec<PathBuf> {
        let Ok(config) = self.resolver.resolve_tsconfig(tsconfig) else {
            return Vec::new();
        };
        config
            .extended_paths()
            .iter()
            .map(|path| self.on_disk(path))
            .collect()
    }

    /// The `rootDirs` of the configuration that governs `from_file`.
    ///
    /// The configuration is found as TypeScript finds the project of an open
    /// file: the nearest `tsconfig.json`, else `jsconfig.json`, then its
    /// `references`. `extends` is followed, and a `rootDirs` entry is relative
    /// to the configuration that declares it.
    pub fn root_dirs(&self, from_file: &Path) -> RootDirs {
        let from = if from_file.is_absolute() {
            from_file.to_path_buf()
        } else {
            self.root.join(from_file)
        };
        let undetermined = RootDirs {
            dirs: Vec::new(),
            determined: false,
        };
        let config = match self.resolver.find_tsconfig(&from) {
            Ok(Some(config)) if config.diagnostics().is_empty() => config,
            Ok(Some(_)) | Err(_) => return undetermined,
            Ok(None) => {
                return RootDirs {
                    dirs: Vec::new(),
                    determined: true,
                }
            }
        };
        let Some(absolute) = &config.compiler_options.root_dirs else {
            return RootDirs {
                dirs: Vec::new(),
                determined: true,
            };
        };
        let mut dirs = Vec::new();
        for dir in absolute {
            let Ok(relative) = dir.strip_prefix(&self.root) else {
                return undetermined;
            };
            dirs.push(relative.to_string_lossy().replace('\\', "/"));
        }
        RootDirs {
            dirs,
            determined: true,
        }
    }

    fn on_disk(&self, path: &Path) -> PathBuf {
        self.links
            .iter()
            .find_map(|(link, target)| path.strip_prefix(link).ok().map(|rest| target.join(rest)))
            .unwrap_or_else(|| path.to_path_buf())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolves `specifier` as TypeScript resolves it for `from_file`.
    ///
    /// A relative `from_file` is taken relative to the repository root.
    pub fn resolve(&self, from_file: &Path, specifier: &str) -> ReplayOutcome {
        self.resolve_with(&self.resolver, from_file, specifier)
    }

    pub fn resolve_with_root_config(&self, from_file: &Path, specifier: &str) -> Option<PathBuf> {
        match self.resolve_with(&self.root_config_resolver, from_file, specifier) {
            ReplayOutcome::File(path) => Some(path),
            _ => None,
        }
    }

    fn resolve_with(
        &self,
        resolver: &ResolverGeneric<WorkspaceOverlayFs>,
        from_file: &Path,
        specifier: &str,
    ) -> ReplayOutcome {
        let from = if from_file.is_absolute() {
            from_file.to_path_buf()
        } else {
            self.root.join(from_file)
        };
        let resolution = match resolver.resolve_dts(&from, specifier) {
            Ok(resolution) => resolution,
            Err(error) if is_nothing_found(&error) => return ReplayOutcome::NotFound,
            Err(error) => {
                return ReplayOutcome::Error {
                    kind: error_kind(&error),
                    reason: error.to_string(),
                }
            }
        };
        let path = resolution.path().to_path_buf();
        let in_repo = path.strip_prefix(&self.root).is_ok_and(|rest| {
            !rest
                .components()
                .any(|c| c.as_os_str() == std::ffi::OsStr::new("node_modules"))
        });
        if in_repo {
            ReplayOutcome::File(path)
        } else {
            ReplayOutcome::NodeModules
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::workspace::WorkspacePackage;
    use tempfile::TempDir;

    fn write(root: &Path, relative: &str, content: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn package(root: &Path, name: &str, dir: &str) -> WorkspacePackage {
        WorkspacePackage {
            name: name.to_owned(),
            path: root.join(dir),
            main_entry: None,
            source_entry: None,
        }
    }

    fn list_files(dir: &Path, root: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                list_files(&path, root, out);
            } else {
                out.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }

    fn disk_snapshot(root: &Path) -> Arc<RepoSnapshot> {
        let mut files = Vec::new();
        list_files(root, root, &mut files);
        files.retain(|f| !f.starts_with("node_modules/"));
        Arc::new(RepoSnapshot::new(
            root,
            files.iter().map(String::as_str),
            |path| std::fs::read_to_string(path),
        ))
    }

    fn overlay(root: &Path, packages: Vec<WorkspacePackage>) -> WorkspaceOverlayFs {
        let root = root.canonicalize().unwrap();
        WorkspaceOverlayFs::new(
            &root,
            &WorkspaceTopology::new(root.clone(), packages),
            disk_snapshot(&root),
        )
    }

    fn workspace() -> TempDir {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "packages/lib/package.json", r#"{"name":"lib"}"#);
        write(
            dir.path(),
            "packages/scoped/package.json",
            r#"{"name":"@demo/scoped"}"#,
        );
        write(
            dir.path(),
            "packages/scoped/src/index.ts",
            "export const a = 1;\n",
        );
        dir
    }

    #[test]
    fn overlay_links_a_workspace_package_into_node_modules() {
        let dir = workspace();
        let root = dir.path().canonicalize().unwrap();
        let fs = overlay(&root, vec![package(&root, "lib", "packages/lib")]);

        let link = root.join("node_modules/lib");
        assert!(fs.symlink_metadata(&link).unwrap().is_symlink());
        assert!(fs.metadata(&link).unwrap().is_dir());
        assert_eq!(fs.read_link(&link).unwrap(), root.join("packages/lib"));
        assert_eq!(
            fs.read_to_string(&link.join("package.json")).unwrap(),
            r#"{"name":"lib"}"#
        );
    }

    #[test]
    fn overlay_creates_the_scope_directory_of_a_scoped_package() {
        let dir = workspace();
        let root = dir.path().canonicalize().unwrap();
        let fs = overlay(
            &root,
            vec![package(&root, "@demo/scoped", "packages/scoped")],
        );

        assert!(fs.metadata(&root.join("node_modules")).unwrap().is_dir());
        assert!(fs
            .metadata(&root.join("node_modules/@demo"))
            .unwrap()
            .is_dir());
        assert!(!fs
            .symlink_metadata(&root.join("node_modules/@demo"))
            .unwrap()
            .is_symlink());
        assert!(fs
            .metadata(&root.join("node_modules/@demo/scoped/src/index.ts"))
            .unwrap()
            .is_file());
    }

    #[test]
    fn overlay_has_no_link_for_a_package_whose_directory_is_missing() {
        let dir = workspace();
        let root = dir.path().canonicalize().unwrap();
        let fs = overlay(&root, vec![package(&root, "gone", "packages/gone")]);

        let link = root.join("node_modules/gone");
        assert_eq!(
            fs.metadata(&link).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            fs.read_to_string(&link.join("package.json"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }

    fn replay(dir: &TempDir, packages: Vec<WorkspacePackage>) -> TsReplay {
        let root = dir.path().canonicalize().unwrap();
        let snapshot = disk_snapshot(&root);
        TsReplay::new(
            &root,
            &WorkspaceTopology::new(root.clone(), packages),
            snapshot,
        )
        .unwrap()
    }

    #[test]
    fn resolve_ignores_a_file_that_is_on_disk_but_not_in_the_snapshot() {
        let dir = workspace();
        write(dir.path(), "src/a.ts", "import './b';\n");
        write(dir.path(), "src/b.ts", "export const b = 1;\n");
        let root = dir.path().canonicalize().unwrap();
        let snapshot = Arc::new(RepoSnapshot::new(&root, ["src/a.ts"], |_| {
            Err(io::ErrorKind::NotFound.into())
        }));
        let replay = TsReplay::new(
            &root,
            &WorkspaceTopology::new(root.clone(), Vec::new()),
            snapshot,
        )
        .unwrap();

        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "./b"),
            ReplayOutcome::NotFound
        );
    }

    #[test]
    fn a_listed_snapshot_has_the_listed_files_and_their_folders_only() {
        let dir = workspace();
        write(dir.path(), "src/a.ts", "");
        write(dir.path(), "src/b.ts", "");
        let root = dir.path().canonicalize().unwrap();
        let listed = Arc::new(FxHashSet::from_iter(["src/a.ts".to_owned()]));
        let snapshot = RepoSnapshot::listed(&root, listed);

        assert!(snapshot.is_file(&root.join("src/a.ts")));
        assert!(!snapshot.is_file(&root.join("src/b.ts")));
        assert!(snapshot.is_dir(&root.join("src")));
        assert!(!snapshot.is_dir(&root.join("src/a.ts")));
        std::fs::create_dir_all(root.join("empty")).unwrap();
        assert!(snapshot.is_dir(&root));
        assert!(!snapshot.is_dir(&root.join("empty")));
    }

    #[test]
    fn resolve_finds_a_file_that_is_in_the_snapshot_but_not_on_disk() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let snapshot = Arc::new(RepoSnapshot::new(&root, ["src/a.ts", "src/b.ts"], |_| {
            Err(io::ErrorKind::NotFound.into())
        }));
        let replay = TsReplay::new(
            &root,
            &WorkspaceTopology::new(root.clone(), Vec::new()),
            snapshot,
        )
        .unwrap();

        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "./b"),
            ReplayOutcome::File(root.join("src/b.ts"))
        );
    }

    #[test]
    fn resolve_reads_a_tsconfig_from_the_snapshot() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let config = r#"{"compilerOptions":{"baseUrl":".","paths":{"@app/*":["src/*"]}}}"#;
        let snapshot = Arc::new(RepoSnapshot::new(
            &root,
            ["tsconfig.json", "src/a.ts", "src/b.ts"],
            |path| match path.file_name().and_then(|n| n.to_str()) {
                Some("tsconfig.json") => Ok(config.to_owned()),
                _ => Err(io::ErrorKind::NotFound.into()),
            },
        ));
        let replay = TsReplay::new(
            &root,
            &WorkspaceTopology::new(root.clone(), Vec::new()),
            snapshot,
        )
        .unwrap();

        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "@app/b"),
            ReplayOutcome::File(root.join("src/b.ts"))
        );
    }

    #[test]
    fn resolve_with_root_config_uses_the_paths_of_the_root_tsconfig() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let root_config = r#"{"compilerOptions":{"paths":{"@app/*":["./src/*"]}}}"#;
        let snapshot = Arc::new(RepoSnapshot::new(
            &root,
            ["tsconfig.json", "app/tsconfig.json", "app/a.ts", "src/b.ts"],
            |path| match path.strip_prefix(&root).ok().and_then(Path::to_str) {
                Some("tsconfig.json") => Ok(root_config.to_owned()),
                Some("app/tsconfig.json") => Ok("{}".to_owned()),
                _ => Err(io::ErrorKind::NotFound.into()),
            },
        ));
        let replay = TsReplay::new(
            &root,
            &WorkspaceTopology::new(root.clone(), Vec::new()),
            snapshot,
        )
        .unwrap();

        assert_eq!(
            replay.resolve(Path::new("app/a.ts"), "@app/b"),
            ReplayOutcome::NotFound
        );
        assert_eq!(
            replay.resolve_with_root_config(Path::new("app/a.ts"), "@app/b"),
            Some(root.join("src/b.ts"))
        );
        assert_eq!(
            replay.resolve_with_root_config(Path::new("app/a.ts"), "@app/missing"),
            None
        );
    }

    #[test]
    fn resolve_returns_the_file_of_a_relative_import() {
        let dir = workspace();
        write(dir.path(), "src/a.ts", "import './b';\n");
        write(dir.path(), "src/b.ts", "export const b = 1;\n");
        let replay = replay(&dir, Vec::new());

        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "./b"),
            ReplayOutcome::File(replay.root().join("src/b.ts"))
        );
    }

    #[test]
    fn resolve_returns_a_workspace_package_file_through_the_overlay() {
        let dir = workspace();
        write(dir.path(), "src/a.ts", "import '@demo/scoped';\n");
        write(
            dir.path(),
            "packages/scoped/package.json",
            r#"{"name":"@demo/scoped","types":"./src/index.ts"}"#,
        );
        let root = dir.path().canonicalize().unwrap();
        let replay = replay(
            &dir,
            vec![package(&root, "@demo/scoped", "packages/scoped")],
        );

        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "@demo/scoped"),
            ReplayOutcome::File(root.join("packages/scoped/src/index.ts"))
        );
    }

    #[test]
    fn resolve_returns_node_modules_for_an_installed_package() {
        let dir = workspace();
        write(dir.path(), "src/a.ts", "import 'dep';\n");
        write(
            dir.path(),
            "node_modules/dep/package.json",
            r#"{"name":"dep","types":"index.d.ts"}"#,
        );
        write(dir.path(), "node_modules/dep/index.d.ts", "export {};\n");
        let replay = replay(&dir, Vec::new());

        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "dep"),
            ReplayOutcome::NodeModules
        );
    }

    #[test]
    fn resolve_returns_not_found_for_a_missing_file() {
        let dir = workspace();
        write(dir.path(), "src/a.ts", "import './missing';\n");
        let replay = replay(&dir, Vec::new());

        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "./missing"),
            ReplayOutcome::NotFound
        );
        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "not-installed"),
            ReplayOutcome::NotFound
        );
    }

    #[test]
    fn resolve_returns_error_for_a_malformed_package_json() {
        let dir = workspace();
        write(dir.path(), "src/package.json", "{\"name\":");
        write(dir.path(), "src/a.ts", "import 'dep';\n");
        let replay = replay(&dir, Vec::new());

        let outcome = replay.resolve(Path::new("src/a.ts"), "dep");
        assert!(
            matches!(
                outcome,
                ReplayOutcome::Error {
                    kind: ReplayErrorKind::Manifest,
                    ..
                }
            ),
            "{outcome:?}"
        );
    }

    #[test]
    fn resolve_ignores_a_malformed_tsconfig() {
        let dir = workspace();
        write(dir.path(), "tsconfig.json", "{\"compilerOptions\":");
        write(dir.path(), "src/a.ts", "import './b';\n");
        write(dir.path(), "src/b.ts", "export const b = 1;\n");
        let replay = replay(&dir, Vec::new());

        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "./b"),
            ReplayOutcome::File(replay.root().join("src/b.ts"))
        );
        assert_eq!(
            replay.resolve(Path::new("src/a.ts"), "dep"),
            ReplayOutcome::NotFound
        );
    }

    fn json_error() -> ResolveError {
        ResolveError::from_serde_json_error(
            PathBuf::from("package.json"),
            &serde_json::from_str::<serde_json::Value>("{").unwrap_err(),
        )
    }

    #[test]
    fn error_kind_maps_a_package_json_error_to_manifest() {
        let path = PathBuf::from("package.json");
        let errors = [
            json_error(),
            ResolveError::InvalidModuleSpecifier("x".into(), path.clone()),
            ResolveError::InvalidPackageTarget("x".into(), "y".into(), path.clone()),
            ResolveError::InvalidPackageConfig(path.clone()),
            ResolveError::InvalidPackageConfigDefault(path.clone()),
            ResolveError::InvalidPackageConfigDirectory(path),
        ];
        for error in errors {
            assert_eq!(error_kind(&error), ReplayErrorKind::Manifest, "{error:?}");
        }
    }

    #[test]
    fn error_kind_maps_a_tsconfig_error_to_config() {
        let path = PathBuf::from("tsconfig.json");
        let errors = [
            ResolveError::TsconfigNotFound(path.clone()),
            ResolveError::TsconfigSelfReference(path.clone()),
            ResolveError::TsconfigLoadFailed {
                path,
                source: Box::new(json_error()),
            },
        ];
        for error in errors {
            assert_eq!(error_kind(&error), ReplayErrorKind::Config, "{error:?}");
        }
    }

    #[test]
    fn error_kind_maps_an_io_error_to_io() {
        let error = ResolveError::from(io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(error_kind(&error), ReplayErrorKind::Io);
    }

    #[test]
    fn error_kind_maps_the_other_errors_to_unresolvable() {
        let errors = [
            ResolveError::Recursion,
            ResolveError::PathNotSupported(PathBuf::from("x")),
            ResolveError::Unimplemented("x"),
        ];
        for error in errors {
            assert_eq!(
                error_kind(&error),
                ReplayErrorKind::Unresolvable,
                "{error:?}"
            );
        }
    }
}
