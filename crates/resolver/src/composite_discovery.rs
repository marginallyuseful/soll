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
    workspace::{WorkspaceDiscovery, WorkspaceTopology},
};

use crate::package_json_discovery::PackageJsonWorkspaceDiscovery;
use crate::pnpm_discovery::PnpmWorkspaceDiscovery;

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
    fn discover(&self, root: &Path) -> Result<WorkspaceTopology, DiagnosticBag> {
        if root.join("pnpm-workspace.yaml").is_file() {
            return PnpmWorkspaceDiscovery::new().discover(root);
        }

        match PackageJsonWorkspaceDiscovery::new().discover(root) {
            Ok(topology) => Ok(topology),
            Err(_) => Ok(WorkspaceTopology::new(root.to_path_buf(), Vec::new())),
        }
    }
}
