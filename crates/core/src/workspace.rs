use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::DiagnosticBag;
use crate::vfs::Vfs;

/// A single package (project) discovered inside a workspace.
///
/// Corresponds to a directory with a `package.json` (or equivalent manifest)
/// that participates in the monorepo's dependency graph.
///
/// Implements `Serialize`/`Deserialize` so workspace topology can be cached to
/// disk and restored without re-running discovery.
///
/// Implements `PartialEq` to enable cache round-trip assertions in tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspacePackage {
    /// The `"name"` field from `package.json`.
    pub name: String,
    /// Absolute path to the package directory.
    pub path: PathBuf,
    /// The `"main"` entry point from `package.json`, if present.
    pub main_entry: Option<String>,
    /// Source-preferred entry point (from `types`/`typings`, `exports["."]["types"]`,
    /// or source probing). When present, resolvers should prefer this over `main_entry`
    /// because it points to a source file rather than a dist artifact.
    pub source_entry: Option<String>,
}

/// Indexed view of all packages in a workspace, keyed by name for fast lookup.
///
/// Constructed by [`WorkspaceDiscovery::discover`] and passed to the resolver
/// so it can map bare specifiers (e.g. `"@scope/pkg"`) to on-disk paths.
///
/// Implements `Serialize`/`Deserialize` so topology can be stored to disk and
/// restored without re-running discovery. The `by_name` index is included in
/// serialization — it is deterministic given `packages`, so round-tripping it
/// directly is simpler and cheaper than rebuilding it on every deserialization.
///
/// Implements `Clone` so the cached topology can be stored and returned from
/// the topology cache without a full re-discovery.
///
/// Implements `PartialEq` to enable cache round-trip assertions in tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceTopology {
    root: PathBuf,
    packages: Vec<WorkspacePackage>,
    by_name: BTreeMap<String, usize>,
}

impl WorkspaceTopology {
    /// Builds a topology from a root path and a pre-collected list of packages.
    ///
    /// Indexes packages by name for O(1) lookup via [`find_by_name`](Self::find_by_name).
    pub fn new(root: PathBuf, packages: Vec<WorkspacePackage>) -> Self {
        let by_name = packages
            .iter()
            .enumerate()
            .map(|(i, pkg)| (pkg.name.clone(), i))
            .collect();
        Self {
            root,
            packages,
            by_name,
        }
    }

    /// Creates an empty topology with no packages, rooted at the current directory.
    ///
    /// Useful in tests and as a default when no workspace discovery has been run.
    pub fn empty() -> Self {
        Self {
            root: PathBuf::new(),
            packages: Vec::new(),
            by_name: BTreeMap::new(),
        }
    }

    /// Returns all packages in discovery order.
    pub fn packages(&self) -> &[WorkspacePackage] {
        &self.packages
    }

    /// Looks up a package by its manifest name (e.g. `"@scope/utils"`).
    pub fn find_by_name(&self, name: &str) -> Option<&WorkspacePackage> {
        self.by_name.get(name).map(|&i| &self.packages[i])
    }

    /// Returns the workspace root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the total number of packages in the workspace.
    pub fn len(&self) -> usize {
        self.packages.len()
    }

    /// Returns `true` when the workspace contains no packages.
    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    /// Merges all packages from `other` into this topology.
    ///
    /// Packages with a name that already exists in `self` are skipped to avoid
    /// duplicates. Used by composite discovery to combine topologies from
    /// multiple strategies (e.g. JS packages + Cargo crates).
    pub fn merge(&mut self, other: WorkspaceTopology) {
        for pkg in other.packages {
            if self.by_name.contains_key(&pkg.name) {
                continue;
            }
            let idx = self.packages.len();
            self.by_name.insert(pkg.name.clone(), idx);
            self.packages.push(pkg);
        }
    }
}

/// Trait for discovering workspace packages from a root directory.
///
/// Implementations walk the filesystem starting at `root`, locate package
/// manifests, and return a [`WorkspaceTopology`]. Errors are reported via
/// [`DiagnosticBag`] so that partial results can still be used. All
/// filesystem access goes through the provided [`Vfs`] reference.
pub trait WorkspaceDiscovery {
    /// Discovers all packages under `root` and returns the workspace topology.
    ///
    /// Filesystem access goes through the provided [`Vfs`] trait object,
    /// enabling in-memory testing without touching the real disk.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag>;
}
