//! Composer workspace discovery.
//!
//! Parses `composer.json` at the workspace root to produce a single-package
//! [`WorkspaceTopology`] for PHP Composer projects. Implements the
//! [`WorkspaceDiscovery`] trait from `filescope-core`.
//!
//! # Why single-package only
//!
//! Composer does not have a native monorepo workspace concept equivalent to
//! npm/pnpm workspaces. Each `composer.json` describes exactly one package.
//! The `"name"` field (e.g. `"personio/monolith"`) is used directly as the
//! package name. When the field is absent, an empty string is used as a
//! safe fallback.

use std::path::{Path, PathBuf};

use filescope_core::{
    error::DiagnosticBag,
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology},
};
use serde::Deserialize;

/// Composer workspace discovery implementation.
///
/// Reads `composer.json` from the workspace root and extracts the `"name"`
/// field to build a single-package [`WorkspaceTopology`].
///
/// Returns an empty topology (not an error) when no `composer.json` exists,
/// enabling language auto-detection to safely probe for PHP projects. Also
/// returns an empty topology when the JSON is malformed, so that partial or
/// in-progress projects remain usable.
#[derive(Debug)]
pub struct ComposerWorkspaceDiscovery;

/// Partial deserialization target for `composer.json`.
///
/// Only the `"name"` field is needed for workspace topology construction.
/// All other fields (require, autoload, etc.) are intentionally ignored via
/// `#[serde(deny_unknown_fields)]` being absent — serde's default behaviour
/// already silently ignores unknown fields.
#[derive(Deserialize)]
struct ComposerJson {
    /// The `"name"` field, e.g. `"vendor/package"`. Optional because many
    /// `composer.json` files (e.g. the root of a private app) omit it.
    name: Option<String>,
}

impl WorkspaceDiscovery for ComposerWorkspaceDiscovery {
    /// Discovers the Composer package at `root` and returns a single-package topology.
    ///
    /// Reads `root/composer.json` via `vfs`, parses the JSON, and extracts the
    /// `"name"` field. When the file is absent or malformed, an empty topology is
    /// returned rather than an error — allowing the composite discovery chain to
    /// continue probing for other project types.
    ///
    /// All filesystem access goes through `vfs` — no `std::fs` calls are made.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        let composer_json_path = root.join("composer.json");

        // Return empty topology when no composer.json exists (safe probe for PHP projects).
        if !vfs.is_file(&composer_json_path) {
            return Ok(WorkspaceTopology::empty());
        }

        let content = match vfs.read_to_string(&composer_json_path) {
            Ok(c) => c,
            Err(_) => return Ok(WorkspaceTopology::empty()),
        };

        // Gracefully return empty topology on malformed JSON rather than propagating errors.
        let parsed: ComposerJson = match serde_json::from_str(&content) {
            Ok(p) => p,
            Err(_) => return Ok(WorkspaceTopology::empty()),
        };

        let name = parsed.name.unwrap_or_default();
        let pkg = WorkspacePackage {
            name,
            path: PathBuf::from("."),
            main_entry: None,
            source_entry: None,
        };

        Ok(WorkspaceTopology::new(root.to_path_buf(), vec![pkg]))
    }
}
