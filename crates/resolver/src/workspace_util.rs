//! Shared workspace glob expansion utilities.
//!
//! Provides [`expand_workspace_globs`], which expands glob patterns against
//! a workspace root and reads `package.json` from matching directories to
//! build a list of [`WorkspacePackage`] entries. Used by both pnpm and
//! package.json workspace discovery strategies.

use std::path::Path;

use filescope_core::{
    error::{Diagnostic, DiagnosticBag, ErrorCode},
    workspace::WorkspacePackage,
};

use crate::types::PackageJson;

/// Probes for conventional source entry points when no `types`/`typings`
/// field is declared.
///
/// Checks common source entry locations relative to the package root,
/// in priority order: `src/`, `lib/`, then root. Called during discovery
/// (not at resolve time) to avoid per-import filesystem hits.
pub fn probe_source_entry(pkg_dir: &Path) -> Option<String> {
    for candidate in &[
        "src/index.ts",
        "src/index.tsx",
        "lib/index.ts",
        "lib/index.tsx",
        "index.ts",
        "index.tsx",
    ] {
        if pkg_dir.join(candidate).is_file() {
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
pub fn expand_workspace_globs(
    root: &Path,
    patterns: &[String],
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
            if !entry.is_dir() {
                continue;
            }
            if exclusions.iter().any(|ex| ex.matches_path(&entry)) {
                continue;
            }
            let pkg_json_path = entry.join("package.json");
            if !pkg_json_path.is_file() {
                continue;
            }
            if let Ok(pkg) = PackageJson::from_path(&pkg_json_path) {
                if let Some(ref name) = pkg.name {
                    let source_entry = pkg
                        .source_entry_point()
                        .map(String::from)
                        .or_else(|| probe_source_entry(&entry));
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
