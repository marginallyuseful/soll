//! Composite workspace discovery that tries multiple strategies.
//!
//! Checks for `pnpm-workspace.yaml` first (delegating to
//! [`PnpmWorkspaceDiscovery`](crate::pnpm_discovery::PnpmWorkspaceDiscovery)),
//! then falls back to `package.json` workspaces (via
//! [`PackageJsonWorkspaceDiscovery`](crate::package_json_discovery::PackageJsonWorkspaceDiscovery)),
//! then Composer (via [`ComposerWorkspaceDiscovery`]),
//! then Cargo (via [`CargoWorkspaceDiscovery`](filescope_discovery::CargoWorkspaceDiscovery)),
//! and returns an empty topology when no strategy finds packages.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::FxHashSet;

use filescope_core::{
    error::DiagnosticBag,
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspaceTopology},
};
use filescope_discovery::{CargoWorkspaceDiscovery, ComposerWorkspaceDiscovery};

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
    discover_topology_with_files(root, vfs, None, None)
}

/// Like [`discover_topology`], but derives candidate package directories
/// from `known_files` instead of walking the filesystem, and optionally
/// uses `file_set` for O(1) entry-point probing without VFS calls.
///
/// When `known_files` is `Some`, paths ending in `package.json` are used
/// to identify candidate directories — eliminating all recursive directory
/// traversal I/O. When `None`, falls back to the full directory walk.
///
/// When `file_set` is `Some`, entry-point probing uses O(1) set lookups
/// instead of VFS `is_file()` calls — eliminating up to 6 filesystem reads
/// per package. Pass `None` to use VFS-based probing as before.
pub fn discover_topology_with_files(
    root: &Path,
    vfs: &dyn Vfs,
    known_files: Option<&[PathBuf]>,
    file_set: Option<&FxHashSet<String>>,
) -> WorkspaceTopology {
    // Wrap the caller's borrow in an Arc so child discovery strategies can share
    // it via cheap atomic reference-count increments instead of deep-cloning the
    // entire set (~70 K heap-allocated strings) for each child strategy invocation.
    let file_set_arc = file_set.map(|fs| Arc::new(fs.clone()));
    CompositeWorkspaceDiscovery::new(known_files.map(|f| f.to_vec()), file_set_arc)
        .discover(root, vfs)
        .unwrap_or_else(|_| WorkspaceTopology::new(root.to_path_buf(), Vec::new()))
}

/// Tries pnpm workspace discovery first, falls back to package.json
/// workspaces, then Composer, then Cargo, and returns an empty topology when
/// no strategy finds packages.
///
/// Priority order: `pnpm-workspace.yaml` > `package.json` workspaces >
/// Composer > Cargo > empty.
/// This strategy never returns `Err` — it always gracefully falls back to an
/// empty topology.
pub struct CompositeWorkspaceDiscovery {
    /// Pre-discovered file list forwarded to child discovery strategies.
    known_files: Option<Vec<PathBuf>>,
    /// Root-relative file set for O(1) entry-point probing without VFS calls.
    ///
    /// Stored behind an [`Arc`] so child strategies can take a cheap clone
    /// (atomic reference-count increment) rather than deep-copying the full set
    /// of ~70 K heap-allocated strings for every child strategy invocation.
    file_set: Option<Arc<FxHashSet<String>>>,
}

impl CompositeWorkspaceDiscovery {
    /// Creates a new instance, optionally with a pre-discovered file list
    /// to skip the recursive directory walk during glob expansion, and an
    /// optional file set for O(1) entry-point probing.
    ///
    /// Pass an [`Arc`]-wrapped set so that child strategies share ownership
    /// without deep-cloning the full entry set.
    pub fn new(
        known_files: Option<Vec<PathBuf>>,
        file_set: Option<Arc<FxHashSet<String>>>,
    ) -> Self {
        Self {
            known_files,
            file_set,
        }
    }
}

impl Default for CompositeWorkspaceDiscovery {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl WorkspaceDiscovery for CompositeWorkspaceDiscovery {
    /// Discovers workspace packages by trying strategies in priority order.
    ///
    /// 1. If `pnpm-workspace.yaml` exists, delegates to [`PnpmWorkspaceDiscovery`].
    /// 2. Otherwise, delegates to [`PackageJsonWorkspaceDiscovery`].
    /// 3. If neither JS strategy finds packages, tries [`ComposerWorkspaceDiscovery`].
    /// 4. If Composer finds no packages, tries [`CargoWorkspaceDiscovery`].
    /// 5. If no strategy finds packages, returns an empty topology.
    ///
    /// Priority: pnpm > package.json > Composer > Cargo > empty.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        if vfs.is_file(&root.join("pnpm-workspace.yaml")) {
            let discovery = match (&self.known_files, &self.file_set) {
                (Some(files), Some(fs)) => {
                    // Clone the Arc (cheap atomic increment) — not the underlying set.
                    PnpmWorkspaceDiscovery::with_known_files_and_set(files.clone(), Arc::clone(fs))
                }
                (Some(files), None) => PnpmWorkspaceDiscovery::with_known_files(files.clone()),
                _ => PnpmWorkspaceDiscovery::new(),
            };
            return discovery.discover(root, vfs);
        }

        let discovery = match (&self.known_files, &self.file_set) {
            (Some(files), Some(fs)) => {
                // Clone the Arc (cheap atomic increment) — not the underlying set.
                PackageJsonWorkspaceDiscovery::with_known_files_and_set(
                    files.clone(),
                    Arc::clone(fs),
                )
            }
            (Some(files), None) => PackageJsonWorkspaceDiscovery::with_known_files(files.clone()),
            _ => PackageJsonWorkspaceDiscovery::new(),
        };
        match discovery.discover(root, vfs) {
            Ok(topology) if !topology.is_empty() => return Ok(topology),
            _ => {}
        }

        // Try Composer as fallback before Cargo.
        let composer_topology = ComposerWorkspaceDiscovery
            .discover(root, vfs)
            .unwrap_or_else(|_| WorkspaceTopology::new(root.to_path_buf(), Vec::new()));
        if !composer_topology.is_empty() {
            return Ok(composer_topology);
        }

        // Try Cargo as fallback before returning empty topology.
        let cargo_topology = CargoWorkspaceDiscovery
            .discover(root, vfs)
            .unwrap_or_else(|_| WorkspaceTopology::new(root.to_path_buf(), Vec::new()));
        if !cargo_topology.is_empty() {
            return Ok(cargo_topology);
        }

        Ok(WorkspaceTopology::new(root.to_path_buf(), Vec::new()))
    }
}
