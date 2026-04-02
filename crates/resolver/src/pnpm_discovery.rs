//! pnpm workspace discovery.
//!
//! Parses `pnpm-workspace.yaml` to discover workspace packages and
//! builds a [`WorkspaceTopology`]. Implements the
//! [`WorkspaceDiscovery`] trait.

use std::path::{Path, PathBuf};

use filescope_core::{
    error::{Diagnostic, DiagnosticBag, ErrorCode},
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspaceTopology},
};

use crate::workspace_util::expand_workspace_globs;

/// pnpm workspace discovery implementation.
///
/// Reads `pnpm-workspace.yaml` from the workspace root, expands the
/// `packages` glob patterns, and reads each matching `package.json` to
/// build a [`WorkspaceTopology`].
///
/// When constructed with [`Self::with_known_files`], candidate directories
/// are derived from the file list instead of walking the filesystem.
pub struct PnpmWorkspaceDiscovery {
    /// Pre-discovered file list used to skip the recursive directory walk.
    known_files: Option<Vec<PathBuf>>,
}

impl PnpmWorkspaceDiscovery {
    /// Creates a new pnpm workspace discovery instance that walks the
    /// filesystem to find candidate directories.
    pub fn new() -> Self {
        Self { known_files: None }
    }

    /// Creates an instance that derives candidate directories from
    /// `files` instead of walking the filesystem.
    pub fn with_known_files(files: Vec<PathBuf>) -> Self {
        Self {
            known_files: Some(files),
        }
    }
}

impl Default for PnpmWorkspaceDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceDiscovery for PnpmWorkspaceDiscovery {
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        let yaml_path = root.join("pnpm-workspace.yaml");
        let content = vfs.read_to_string(&yaml_path).map_err(|e| {
            let mut bag = DiagnosticBag::new();
            bag.push(
                Diagnostic::new(
                    ErrorCode::WorkspaceDiscoveryFailed,
                    format!("failed to read pnpm-workspace.yaml: {}", e),
                )
                .with_file(yaml_path.display().to_string()),
            );
            bag
        })?;

        let yaml: serde_yaml::Value = serde_yaml::from_str(&content).map_err(|e| {
            let mut bag = DiagnosticBag::new();
            bag.push(
                Diagnostic::new(
                    ErrorCode::WorkspaceDiscoveryFailed,
                    format!("invalid YAML in pnpm-workspace.yaml: {}", e),
                )
                .with_file(yaml_path.display().to_string()),
            );
            bag
        })?;

        let patterns = yaml
            .get("packages")
            .and_then(|v| v.as_sequence())
            .map(|seq| {
                seq.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let packages =
            expand_workspace_globs(root, &patterns, vfs, self.known_files.as_deref())?;

        Ok(WorkspaceTopology::new(root.to_path_buf(), packages))
    }
}
