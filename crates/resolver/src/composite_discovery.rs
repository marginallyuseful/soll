//! Composite workspace discovery that tries multiple strategies.
//!
//! Checks for `pnpm-workspace.yaml` first (delegating to
//! [`PnpmWorkspaceDiscovery`](crate::pnpm_discovery::PnpmWorkspaceDiscovery)),
//! then falls back to `package.json` workspaces (via
//! [`PackageJsonWorkspaceDiscovery`](crate::package_json_discovery::PackageJsonWorkspaceDiscovery)),
//! and returns an empty topology when neither strategy finds packages.

use std::path::Path;

use filescope_core::{
    error::DiagnosticBag,
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspaceTopology},
};

use crate::package_json_discovery::PackageJsonWorkspaceDiscovery;
use crate::pnpm_discovery::PnpmWorkspaceDiscovery;

/// Runs composite workspace discovery rooted at `root` using `vfs` for all
/// filesystem access. Returns an empty topology when discovery fails or finds
/// no packages — never returns an error.
///
/// Call sites in the CLI and napi layer use this function as the single
/// source of truth for topology construction. Do not call
/// `WorkspaceTopology::new(root, vec![])` at call sites — use this function
/// instead so that real workspace packages are always discovered.
pub fn discover_topology(root: &Path, vfs: &dyn Vfs) -> WorkspaceTopology {
    CompositeWorkspaceDiscovery::new()
        .discover(root, vfs)
        .unwrap_or_else(|_| WorkspaceTopology::new(root.to_path_buf(), Vec::new()))
}

/// Tries pnpm workspace discovery first, falls back to package.json
/// workspaces, and returns an empty topology when neither finds packages.
///
/// Priority order: `pnpm-workspace.yaml` > `package.json` workspaces > empty.
/// This strategy never returns `Err` — it always gracefully falls back to an
/// empty topology.
pub struct CompositeWorkspaceDiscovery;

impl CompositeWorkspaceDiscovery {
    /// Creates a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for CompositeWorkspaceDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceDiscovery for CompositeWorkspaceDiscovery {
    /// Discovers workspace packages by trying strategies in priority order.
    ///
    /// 1. If `pnpm-workspace.yaml` exists, delegates to [`PnpmWorkspaceDiscovery`].
    /// 2. Otherwise, delegates to [`PackageJsonWorkspaceDiscovery`].
    /// 3. If neither succeeds, returns an empty topology.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        if vfs.is_file(&root.join("pnpm-workspace.yaml")) {
            return PnpmWorkspaceDiscovery::new().discover(root, vfs);
        }

        match PackageJsonWorkspaceDiscovery::new().discover(root, vfs) {
            Ok(topology) => Ok(topology),
            Err(_) => Ok(WorkspaceTopology::new(root.to_path_buf(), Vec::new())),
        }
    }
}
