use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use oxc_resolver::{
    FileMetadata, FileSystem, FileSystemOs, ResolveError, ResolveOptions, ResolverGeneric,
    TsconfigDiscovery,
};
use soll_core::workspace::WorkspaceTopology;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayOutcome {
    File(PathBuf),
    NodeModules,
    NotFound,
}

pub struct TsReplay {
    resolver: ResolverGeneric<WorkspaceOverlayFs>,
    root: PathBuf,
}

impl std::fmt::Debug for TsReplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TsReplay")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

struct WorkspaceOverlayFs {
    os: FileSystemOs,
    modules_dir: PathBuf,
    links: HashMap<PathBuf, PathBuf>,
    dirs: HashSet<PathBuf>,
}

impl WorkspaceOverlayFs {
    fn new(root: &Path, topology: &WorkspaceTopology) -> Self {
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
        }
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
        }
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.os.read(path).or_else(|e| match self.mapped(path) {
            Some(real) => self.os.read(&real),
            None => Err(e),
        })
    }

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.os
            .read_to_string(path)
            .or_else(|e| match self.mapped(path) {
                Some(real) => self.os.read_to_string(&real),
                None => Err(e),
            })
    }

    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        self.os.metadata(path).or_else(|e| {
            if let Some(target) = self.link_target(path) {
                return self.os.metadata(target);
            }
            if self.is_virtual_dir(path) {
                return Ok(FileMetadata::new(false, true, false));
            }
            match self.mapped(path) {
                Some(real) => self.os.metadata(&real),
                None => Err(e),
            }
        })
    }

    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        self.os.symlink_metadata(path).or_else(|e| {
            if self.link_target(path).is_some() {
                return Ok(FileMetadata::new(false, true, true));
            }
            if self.is_virtual_dir(path) {
                return Ok(FileMetadata::new(false, true, false));
            }
            match self.mapped(path) {
                Some(real) => self.os.symlink_metadata(&real),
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
        self.os.canonicalize(path).or_else(|e| {
            if let Some(target) = self.link_target(path) {
                return self.os.canonicalize(target);
            }
            match self.mapped(path) {
                Some(real) => self.os.canonicalize(&real),
                None => Err(e),
            }
        })
    }
}

impl TsReplay {
    pub fn new(root: &Path, topology: &WorkspaceTopology) -> Option<Self> {
        let root = root.canonicalize().ok()?;
        let options = ResolveOptions {
            tsconfig: Some(TsconfigDiscovery::Auto),
            condition_names: vec!["import".to_string()],
            symlinks: true,
            ..ResolveOptions::default()
        };
        Some(Self {
            resolver: ResolverGeneric::new_with_file_system(
                WorkspaceOverlayFs::new(&root, topology),
                options,
            ),
            root,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn resolve(&self, from_file: &Path, specifier: &str) -> ReplayOutcome {
        let from = if from_file.is_absolute() {
            from_file.to_path_buf()
        } else {
            self.root.join(from_file)
        };
        let Ok(resolution) = self.resolver.resolve_dts(&from, specifier) else {
            return ReplayOutcome::NotFound;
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
