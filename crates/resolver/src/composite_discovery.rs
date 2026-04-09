//! Composite workspace discovery that tries multiple strategies.
//!
//! Checks for `pnpm-workspace.yaml` first (delegating to
//! [`PnpmWorkspaceDiscovery`](crate::pnpm_discovery::PnpmWorkspaceDiscovery)),
//! then falls back to `package.json` workspaces (via
//! [`PackageJsonWorkspaceDiscovery`](crate::package_json_discovery::PackageJsonWorkspaceDiscovery)),
//! then Composer (via [`ComposerWorkspaceDiscovery`]),
//! and returns an empty topology when no strategy finds packages.

use std::path::{Path, PathBuf};

use filescope_core::{
    error::DiagnosticBag,
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspaceTopology},
};
use filescope_discovery::ComposerWorkspaceDiscovery;

use crate::package_json_discovery::PackageJsonWorkspaceDiscovery;
use crate::pnpm_discovery::PnpmWorkspaceDiscovery;

/// Runs composite workspace discovery rooted at `root` using `vfs` for all
/// filesystem access. Returns an empty topology when discovery fails or finds
/// no packages — never returns an error.
///
/// This variant walks the filesystem to enumerate candidate directories.
/// Prefer [`discover_topology_with_files`] when a pre-discovered file list
/// is available — it skips the recursive walk entirely.
pub fn discover_topology(root: &Path, vfs: &dyn Vfs) -> WorkspaceTopology {
    discover_topology_with_files(root, vfs, None)
}

/// Like [`discover_topology`], but derives candidate package directories
/// from `known_files` instead of walking the filesystem.
///
/// When `known_files` is `Some`, paths ending in `package.json` are used
/// to identify candidate directories — eliminating all recursive directory
/// traversal I/O. When `None`, falls back to the full directory walk.
pub fn discover_topology_with_files(
    root: &Path,
    vfs: &dyn Vfs,
    known_files: Option<&[PathBuf]>,
) -> WorkspaceTopology {
    CompositeWorkspaceDiscovery::new(known_files.map(|f| f.to_vec()))
        .discover(root, vfs)
        .unwrap_or_else(|_| WorkspaceTopology::new(root.to_path_buf(), Vec::new()))
}

/// Tries pnpm workspace discovery first, falls back to package.json
/// workspaces, and returns an empty topology when neither finds packages.
///
/// Priority order: `pnpm-workspace.yaml` > `package.json` workspaces > empty.
/// This strategy never returns `Err` — it always gracefully falls back to an
/// empty topology.
pub struct CompositeWorkspaceDiscovery {
    /// Pre-discovered file list forwarded to child discovery strategies.
    known_files: Option<Vec<PathBuf>>,
}

impl CompositeWorkspaceDiscovery {
    /// Creates a new instance, optionally with a pre-discovered file list
    /// to skip the recursive directory walk during glob expansion.
    pub fn new(known_files: Option<Vec<PathBuf>>) -> Self {
        Self { known_files }
    }
}

impl Default for CompositeWorkspaceDiscovery {
    fn default() -> Self {
        Self::new(None)
    }
}

impl WorkspaceDiscovery for CompositeWorkspaceDiscovery {
    /// Discovers workspace packages by trying strategies in priority order.
    ///
    /// 1. If `pnpm-workspace.yaml` exists, delegates to [`PnpmWorkspaceDiscovery`].
    /// 2. Otherwise, delegates to [`PackageJsonWorkspaceDiscovery`].
    /// 3. If neither JS strategy finds packages, tries [`ComposerWorkspaceDiscovery`].
    /// 4. If no strategy finds packages, returns an empty topology.
    ///
    /// Priority: pnpm > package.json > Composer > empty.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        if vfs.is_file(&root.join("pnpm-workspace.yaml")) {
            let discovery = match &self.known_files {
                Some(files) => PnpmWorkspaceDiscovery::with_known_files(files.clone()),
                None => PnpmWorkspaceDiscovery::new(),
            };
            return discovery.discover(root, vfs);
        }

        let discovery = match &self.known_files {
            Some(files) => PackageJsonWorkspaceDiscovery::with_known_files(files.clone()),
            None => PackageJsonWorkspaceDiscovery::new(),
        };
        match discovery.discover(root, vfs) {
            Ok(topology) if !topology.is_empty() => return Ok(topology),
            _ => {}
        }

        // Try Composer as fallback before returning empty topology.
        let composer_topology = ComposerWorkspaceDiscovery
            .discover(root, vfs)
            .unwrap_or_else(|_| WorkspaceTopology::new(root.to_path_buf(), Vec::new()));
        if !composer_topology.is_empty() {
            return Ok(composer_topology);
        }

        Ok(WorkspaceTopology::new(root.to_path_buf(), Vec::new()))
    }
}
