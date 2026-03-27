//! pnpm workspace discovery.
//!
//! Parses `pnpm-workspace.yaml` to discover workspace packages and
//! builds a [`WorkspaceTopology`]. Implements the
//! [`WorkspaceDiscovery`] trait.

use std::path::Path;

use filescope_core::{
    error::{Diagnostic, DiagnosticBag, ErrorCode},
    workspace::{WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology},
};

use crate::types::PackageJson;

/// pnpm workspace discovery implementation.
///
/// Reads `pnpm-workspace.yaml` from the workspace root, expands the
/// `packages` glob patterns, and reads each matching `package.json` to
/// build a [`WorkspaceTopology`].
pub struct PnpmWorkspaceDiscovery;

impl PnpmWorkspaceDiscovery {
    /// Creates a new pnpm workspace discovery instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for PnpmWorkspaceDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceDiscovery for PnpmWorkspaceDiscovery {
    fn discover(&self, root: &Path) -> Result<WorkspaceTopology, DiagnosticBag> {
        let yaml_path = root.join("pnpm-workspace.yaml");
        let content = std::fs::read_to_string(&yaml_path).map_err(|e| {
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

        let mut packages = Vec::new();

        for pattern in &patterns {
            let glob_pattern = format!("{}/{}", root.display(), pattern);
            let entries = glob::glob(&glob_pattern).map_err(|e| {
                let mut bag = DiagnosticBag::new();
                bag.push(Diagnostic::new(
                    ErrorCode::WorkspaceDiscoveryFailed,
                    format!("invalid glob pattern '{}': {}", pattern, e),
                ));
                bag
            })?;

            for entry in entries.flatten() {
                if !entry.is_dir() {
                    continue;
                }
                let pkg_json_path = entry.join("package.json");
                if !pkg_json_path.is_file() {
                    continue;
                }
                if let Ok(pkg) = PackageJson::from_path(&pkg_json_path) {
                    if let Some(name) = pkg.name {
                        packages.push(WorkspacePackage {
                            name,
                            path: entry,
                            main_entry: pkg.main,
                        });
                    }
                }
            }
        }

        Ok(WorkspaceTopology::new(root.to_path_buf(), packages))
    }
}
