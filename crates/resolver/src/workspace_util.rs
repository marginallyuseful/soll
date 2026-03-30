//! Shared workspace glob expansion utilities.
//!
//! Provides [`expand_workspace_globs`], which expands glob patterns against
//! a workspace root and reads `package.json` from matching directories to
//! build a list of [`WorkspacePackage`] entries. Used by both pnpm and
//! package.json workspace discovery strategies.

use std::path::Path;

use filescope_core::{
    error::{Diagnostic, DiagnosticBag, ErrorCode},
    vfs::Vfs,
    workspace::WorkspacePackage,
};

use crate::types::PackageJson;

/// Probes for conventional source entry points when no `types`/`typings`
/// field is declared.
///
/// Checks common source entry locations relative to the package root,
/// in priority order: `src/`, `lib/`, then root. Called during discovery
/// (not at resolve time) to avoid per-import filesystem hits.
///
/// Filesystem access goes through the provided [`Vfs`] trait object,
/// enabling in-memory testing without touching the real disk.
pub fn probe_source_entry(pkg_dir: &Path, vfs: &dyn Vfs) -> Option<String> {
    for candidate in &[
        "src/index.ts",
        "src/index.tsx",
        "lib/index.ts",
        "lib/index.tsx",
        "index.ts",
        "index.tsx",
    ] {
        if vfs.is_file(&pkg_dir.join(candidate)) {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Expands glob patterns against a workspace root and discovers packages.
///
/// For each positive pattern, constructs a glob rooted at `root`, iterates
/// matching directories, reads `package.json`, and collects entries that have
/// a `name` field. Directories without `package.json` or without a `name` are
/// silently skipped.
///
/// Negation patterns (prefixed with `!`) are collected and used to exclude
/// matching directories from the results. A directory is excluded when any
/// negation pattern matches its path relative to `root`.
/// Filesystem access goes through the provided [`Vfs`] trait object,
/// enabling in-memory testing without touching the real disk. Note that
/// glob expansion still uses the real filesystem (via the `glob` crate)
/// since `Vfs` does not expose directory listing -- only existence checks
/// and file reads are virtualized.
pub fn expand_workspace_globs(
    root: &Path,
    patterns: &[String],
    vfs: &dyn Vfs,
) -> Result<Vec<WorkspacePackage>, DiagnosticBag> {
    let mut exclusions = Vec::new();
    for pattern in patterns {
        if let Some(negated) = pattern.strip_prefix('!') {
            let glob_pattern = format!("{}/{}", root.display(), negated);
            let compiled = glob::Pattern::new(&glob_pattern).map_err(|e| {
                let mut bag = DiagnosticBag::new();
                bag.push(Diagnostic::new(
                    ErrorCode::WorkspaceDiscoveryFailed,
                    format!("invalid negation pattern '{}': {}", pattern, e),
                ));
                bag
            })?;
            exclusions.push(compiled);
        }
    }

    let mut packages = Vec::new();

    for pattern in patterns {
        if pattern.starts_with('!') {
            continue;
        }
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
            if !vfs.is_dir(&entry) {
                continue;
            }
            if exclusions.iter().any(|ex| ex.matches_path(&entry)) {
                continue;
            }
            let pkg_json_path = entry.join("package.json");
            if !vfs.is_file(&pkg_json_path) {
                continue;
            }
            if let Ok(pkg) = PackageJson::from_path(&pkg_json_path, vfs) {
                if let Some(ref name) = pkg.name {
                    let source_entry = pkg
                        .source_entry_point()
                        .or_else(|| probe_source_entry(&entry, vfs));
                    packages.push(WorkspacePackage {
                        name: name.clone(),
                        path: entry,
                        main_entry: pkg.main.clone(),
                        source_entry,
                    });
                }
            }
        }
    }

    Ok(packages)
}
