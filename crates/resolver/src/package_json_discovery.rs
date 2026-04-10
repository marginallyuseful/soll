//! npm/Yarn workspace discovery via `package.json` `"workspaces"` field.
//!
//! Reads the root `package.json`, extracts workspace glob patterns from
//! either the array form (`"workspaces": ["packages/*"]`) or Yarn's object
//! form (`"workspaces": { "packages": ["packages/*"] }`), and delegates to
//! [`expand_workspace_globs`](crate::workspace_util::expand_workspace_globs).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::FxHashSet;

use filescope_core::{
    error::{Diagnostic, DiagnosticBag, ErrorCode},
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspaceTopology},
};

use crate::workspace_util::expand_workspace_globs;

/// Discovers workspace packages from the `"workspaces"` field in a root
/// `package.json`, supporting both the array form and Yarn's object form.
///
/// Array form: `{ "workspaces": ["packages/*", "apps/*"] }`
/// Object form: `{ "workspaces": { "packages": ["packages/*"] } }`
///
/// When constructed with [`Self::with_known_files`], candidate directories
/// are derived from the file list instead of walking the filesystem.
/// When constructed with [`Self::with_known_files_and_set`], entry-point
/// probing also uses O(1) set lookups instead of VFS `is_file()` calls.
pub struct PackageJsonWorkspaceDiscovery {
    /// Pre-discovered file list used to skip the recursive directory walk.
    known_files: Option<Vec<PathBuf>>,
    /// Root-relative file set for O(1) entry-point probing without VFS calls.
    ///
    /// Stored behind an [`Arc`] so the set is shared with sibling strategies
    /// via cheap atomic reference-count increments rather than deep copies.
    file_set: Option<Arc<FxHashSet<String>>>,
}

impl PackageJsonWorkspaceDiscovery {
    /// Creates a new instance that walks the filesystem to find candidate
    /// directories.
    pub fn new() -> Self {
        Self {
            known_files: None,
            file_set: None,
        }
    }

    /// Creates an instance that derives candidate directories from
    /// `files` instead of walking the filesystem.
    pub fn with_known_files(files: Vec<PathBuf>) -> Self {
        Self {
            known_files: Some(files),
            file_set: None,
        }
    }

    /// Creates an instance that derives candidate directories from `files`
    /// and uses `file_set` for O(1) entry-point probing without VFS calls.
    ///
    /// Accepts an [`Arc`]-wrapped set so the caller can share it across
    /// multiple strategies via cheap atomic reference-count clones.
    pub fn with_known_files_and_set(files: Vec<PathBuf>, file_set: Arc<FxHashSet<String>>) -> Self {
        Self {
            known_files: Some(files),
            file_set: Some(file_set),
        }
    }
}

impl Default for PackageJsonWorkspaceDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceDiscovery for PackageJsonWorkspaceDiscovery {
    /// Reads `root/package.json`, extracts workspace patterns, and discovers
    /// packages via glob expansion. Returns a `WorkspaceDiscoveryFailed`
    /// diagnostic when `package.json` is missing, unreadable, or lacks a
    /// valid `workspaces` field.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        let pkg_json_path = root.join("package.json");
        let content = vfs.read_to_string(&pkg_json_path).map_err(|e| {
            let mut bag = DiagnosticBag::new();
            bag.push(
                Diagnostic::new(
                    ErrorCode::WorkspaceDiscoveryFailed,
                    format!("failed to read package.json: {}", e),
                )
                .with_file(pkg_json_path.display().to_string()),
            );
            bag
        })?;

        let raw: serde_json::Value = serde_json::from_str(&content).map_err(|e| {
            let mut bag = DiagnosticBag::new();
            bag.push(
                Diagnostic::new(
                    ErrorCode::WorkspaceDiscoveryFailed,
                    format!("invalid JSON in package.json: {}", e),
                )
                .with_file(pkg_json_path.display().to_string()),
            );
            bag
        })?;

        let patterns = extract_workspace_patterns(&raw).ok_or_else(|| {
            let mut bag = DiagnosticBag::new();
            bag.push(
                Diagnostic::new(
                    ErrorCode::WorkspaceDiscoveryFailed,
                    "package.json has no valid workspaces field".to_string(),
                )
                .with_file(pkg_json_path.display().to_string()),
            );
            bag
        })?;

        let packages = expand_workspace_globs(
            root,
            &patterns,
            vfs,
            self.known_files.as_deref(),
            // Deref Arc<FxHashSet<String>> → &FxHashSet<String> so expand_workspace_globs
            // receives a plain reference; it borrows but never stores the set.
            self.file_set.as_deref(),
        )?;

        Ok(WorkspaceTopology::new(root.to_path_buf(), packages))
    }
}

/// Extracts workspace glob patterns from a parsed `package.json` value.
///
/// Supports two forms:
/// - **Array**: `"workspaces": ["packages/*", "apps/*"]`
/// - **Object** (Yarn): `"workspaces": { "packages": ["packages/*"] }`
///
/// Returns `None` when the `workspaces` field is absent or has an
/// unrecognised shape.
fn extract_workspace_patterns(raw: &serde_json::Value) -> Option<Vec<String>> {
    let workspaces = raw.get("workspaces")?;

    // Array form: ["packages/*", "apps/*"]
    if let Some(arr) = workspaces.as_array() {
        let patterns: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        return Some(patterns);
    }

    // Object form (Yarn): { "packages": ["packages/*"] }
    if let Some(obj) = workspaces.as_object() {
        if let Some(pkgs) = obj.get("packages").and_then(|v| v.as_array()) {
            let patterns: Vec<String> = pkgs
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            return Some(patterns);
        }
    }

    None
}
