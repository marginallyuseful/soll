//! Cargo workspace discovery.
//!
//! Parses `Cargo.toml` at the workspace root to produce a [`WorkspaceTopology`]
//! for Rust Cargo projects. Implements the [`WorkspaceDiscovery`] trait from
//! `filescope-core`.
//!
//! # Supported project layouts
//!
//! 1. **Single crate** — `Cargo.toml` with a `[package]` section and no
//!    `[workspace]` section. Normalised to a one-member topology rooted at `"."`.
//!
//! 2. **Regular workspace** — `Cargo.toml` with `[workspace]` and a `members`
//!    list. Each member path is resolved relative to the root, and the member's
//!    own `Cargo.toml` is parsed for the crate name.
//!
//! 3. **Virtual workspace** — `Cargo.toml` with `[workspace]` but no
//!    `[package]`. Treated identically to a regular workspace.
//!
//! 4. **Glob members** — `members` patterns containing `*` (e.g. `"crates/*"`)
//!    are expanded via `vfs.read_dir()`. Only subdirectories that contain a
//!    `Cargo.toml` are included.
//!
//! # Entry points
//!
//! For each discovered crate, the implementation checks, in order:
//! - `src/lib.rs` — sets `source_entry` when present.
//! - `src/main.rs` — sets `main_entry` when `src/lib.rs` is absent.

use std::path::{Path, PathBuf};

use cargo_toml::Manifest;
use filescope_core::{
    error::DiagnosticBag,
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology},
};

/// Cargo workspace discovery implementation.
///
/// Reads `Cargo.toml` from the workspace root and builds a
/// [`WorkspaceTopology`] containing one entry per discovered Rust crate.
///
/// Returns an empty topology (not an error) when no `Cargo.toml` exists or
/// when the file cannot be parsed, enabling language auto-detection to safely
/// probe for Rust projects without aborting the discovery chain.
#[derive(Debug)]
pub struct CargoWorkspaceDiscovery;

impl WorkspaceDiscovery for CargoWorkspaceDiscovery {
    /// Discovers all Cargo crates under `root` and returns the workspace topology.
    ///
    /// Reads `root/Cargo.toml` via `vfs`, parses it with the `cargo_toml`
    /// crate, and expands workspace members (including glob patterns) into
    /// [`WorkspacePackage`] entries.
    ///
    /// All filesystem access goes through `vfs` — no `std::fs` calls are made.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        let manifest_path = root.join("Cargo.toml");

        // Return empty topology when no Cargo.toml exists (safe probe for Rust projects).
        if !vfs.is_file(&manifest_path) {
            return Ok(WorkspaceTopology::empty());
        }

        let content = match vfs.read_to_string(&manifest_path) {
            Ok(c) => c,
            Err(_) => return Ok(WorkspaceTopology::empty()),
        };

        // Gracefully return empty topology on malformed TOML.
        let manifest: Manifest = match Manifest::from_str(&content) {
            Ok(m) => m,
            Err(_) => return Ok(WorkspaceTopology::empty()),
        };

        // Dispatch to single-crate or workspace handler based on manifest contents.
        if let Some(workspace) = &manifest.workspace {
            // Workspace (regular or virtual): expand members list.
            let packages = discover_workspace_members(root, workspace.members.as_slice(), vfs);
            Ok(WorkspaceTopology::new(root.to_path_buf(), packages))
        } else if let Some(package) = &manifest.package {
            // Single-crate project: normalise to a one-member topology.
            let pkg = build_package(package.name(), PathBuf::from("."), root, vfs);
            Ok(WorkspaceTopology::new(root.to_path_buf(), vec![pkg]))
        } else {
            // Cargo.toml has neither [package] nor [workspace] — treat as empty.
            Ok(WorkspaceTopology::empty())
        }
    }
}

/// Expands workspace member patterns into [`WorkspacePackage`] entries.
///
/// Each `member` string may be a plain relative path (e.g. `"crates/alpha"`)
/// or a single-level glob (e.g. `"crates/*"`). Glob patterns are expanded by
/// listing the parent directory via `vfs.read_dir()` and filtering to
/// sub-directories that contain a `Cargo.toml`.
///
/// Member Cargo.toml files that are missing or unparseable are silently
/// skipped so that partial workspace states remain usable.
fn discover_workspace_members(
    root: &Path,
    members: &[String],
    vfs: &dyn Vfs,
) -> Vec<WorkspacePackage> {
    let mut packages = Vec::new();

    for pattern in members {
        if pattern.contains('*') {
            // Glob pattern: expand the parent directory.
            expand_glob_member(root, pattern, vfs, &mut packages);
        } else {
            // Literal path: resolve and parse directly.
            if let Some(pkg) = resolve_member(root, pattern, vfs) {
                packages.push(pkg);
            }
        }
    }

    packages
}

/// Expands a single-level glob member pattern (e.g. `"crates/*"`) into packages.
///
/// Lists the parent directory indicated by the pattern prefix and includes any
/// subdirectory that contains a `Cargo.toml`. Patterns with `*` in a path
/// component other than the last segment are not supported and are silently
/// skipped.
fn expand_glob_member(
    root: &Path,
    pattern: &str,
    vfs: &dyn Vfs,
    packages: &mut Vec<WorkspacePackage>,
) {
    // Split `crates/*` into `("crates", "*")`.
    let (prefix, _tail) = match pattern.rsplit_once('/') {
        Some(pair) => pair,
        // Pattern with no slash — glob at the root level (e.g. `"*"`).
        None => ("", pattern),
    };

    let search_dir = if prefix.is_empty() {
        root.to_path_buf()
    } else {
        root.join(prefix)
    };

    let entries = match vfs.read_dir(&search_dir) {
        Ok(e) => e,
        Err(_) => return,
    };

    for entry in entries {
        // Only include directories (not stray files).
        if !vfs.is_dir(&entry) {
            continue;
        }

        // Only include directories that contain a Cargo.toml.
        let member_manifest = entry.join("Cargo.toml");
        if !vfs.is_file(&member_manifest) {
            continue;
        }

        // Compute the relative path from the workspace root.
        let rel_path = entry
            .strip_prefix(root)
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|_| entry.clone());

        if let Some(pkg) = parse_member_manifest(root, &rel_path, &member_manifest, vfs) {
            packages.push(pkg);
        }
    }
}

/// Resolves a literal member path and parses its `Cargo.toml`.
///
/// Returns `None` when the member directory has no `Cargo.toml` or when
/// parsing fails, so that the caller can skip the entry gracefully.
fn resolve_member(root: &Path, rel_path: &str, vfs: &dyn Vfs) -> Option<WorkspacePackage> {
    let member_dir = root.join(rel_path);
    let manifest_path = member_dir.join("Cargo.toml");

    if !vfs.is_file(&manifest_path) {
        return None;
    }

    parse_member_manifest(root, &PathBuf::from(rel_path), &manifest_path, vfs)
}

/// Parses a member's `Cargo.toml` and constructs a [`WorkspacePackage`].
///
/// Returns `None` when the file cannot be read or parsed, or when the manifest
/// contains no `[package]` section (which would indicate a nested virtual
/// workspace — an unsupported case that is safely ignored).
fn parse_member_manifest(
    root: &Path,
    rel_path: &Path,
    manifest_path: &Path,
    vfs: &dyn Vfs,
) -> Option<WorkspacePackage> {
    let content = vfs.read_to_string(manifest_path).ok()?;
    let manifest: Manifest = Manifest::from_str(&content).ok()?;
    let package = manifest.package.as_ref()?;
    Some(build_package(
        package.name(),
        rel_path.to_path_buf(),
        root,
        vfs,
    ))
}

/// Constructs a [`WorkspacePackage`] and probes for conventional entry points.
///
/// Checks `src/lib.rs` first (sets `source_entry`), then falls back to
/// `src/main.rs` (sets `main_entry`). The `crate_root` is the absolute path
/// to the crate directory; `rel_path` is its path relative to the workspace root.
fn build_package(
    name: &str,
    rel_path: PathBuf,
    workspace_root: &Path,
    vfs: &dyn Vfs,
) -> WorkspacePackage {
    // Resolve the absolute path to this crate's directory.
    let abs_crate_root = if rel_path.as_os_str() == "." {
        workspace_root.to_path_buf()
    } else {
        workspace_root.join(&rel_path)
    };

    let lib_rs = abs_crate_root.join("src/lib.rs");
    let main_rs = abs_crate_root.join("src/main.rs");

    let (source_entry, main_entry) = if vfs.is_file(&lib_rs) {
        // src/lib.rs takes priority: set source_entry, leave main_entry empty.
        (Some("src/lib.rs".to_string()), None)
    } else if vfs.is_file(&main_rs) {
        // Only src/main.rs exists: set main_entry.
        (None, Some("src/main.rs".to_string()))
    } else {
        (None, None)
    };

    WorkspacePackage {
        name: name.to_string(),
        path: rel_path,
        main_entry,
        source_entry,
    }
}
