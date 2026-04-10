//! Shared workspace glob expansion utilities.
//!
//! Provides [`expand_workspace_globs`], which expands glob patterns against
//! a workspace root and reads `package.json` from matching directories to
//! build a list of [`WorkspacePackage`] entries. Used by both pnpm and
//! package.json workspace discovery strategies.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use rustc_hash::FxHashSet;

use filescope_core::{
    error::{Diagnostic, DiagnosticBag, ErrorCode},
    vfs::Vfs,
    workspace::WorkspacePackage,
};
use ignore::gitignore::{Gitignore, GitignoreBuilder};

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

/// Probes for conventional source entry points using an in-memory file set.
///
/// An O(1) alternative to [`probe_source_entry`] for use when the full set
/// of root-relative file paths is already available (e.g. from the git index
/// snapshot). Avoids up to 6 VFS `is_file()` filesystem calls per package by
/// checking against a pre-built [`FxHashSet`] instead.
///
/// `pkg_dir_relative` must be a root-relative forward-slash path to the
/// package directory (e.g. `"packages/utils"`). An empty string means the
/// package is at the workspace root.
pub fn probe_source_entry_from_set(
    pkg_dir_relative: &str,
    file_set: &FxHashSet<String>,
) -> Option<String> {
    for candidate in &[
        "src/index.ts",
        "src/index.tsx",
        "lib/index.ts",
        "lib/index.tsx",
        "index.ts",
        "index.tsx",
    ] {
        let key = if pkg_dir_relative.is_empty() {
            candidate.to_string()
        } else {
            format!("{pkg_dir_relative}/{candidate}")
        };
        if file_set.contains(&key) {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Expands glob patterns against a workspace root and discovers packages.
///
/// For each positive pattern, constructs a glob rooted at `root`, walks the
/// directory tree via [`Vfs::read_dir`], and matches paths against the
/// compiled glob pattern. Reads `package.json` from matching directories
/// and collects entries that have a `name` field. Directories without
/// `package.json` or without a `name` are silently skipped.
///
/// Negation patterns (prefixed with `!`) are collected and used to exclude
/// matching directories from the results. A directory is excluded when any
/// negation pattern matches its path relative to `root`.
///
/// When `file_set` is `Some`, entry-point probing uses [`probe_source_entry_from_set`]
/// for O(1) in-memory lookups instead of VFS `is_file()` calls — eliminating
/// up to 6 filesystem reads per package.
///
/// All filesystem access goes through the provided [`Vfs`] trait object,
/// enabling fully in-memory testing without touching the real disk.
pub fn expand_workspace_globs(
    root: &Path,
    patterns: &[String],
    vfs: &dyn Vfs,
    known_files: Option<&[PathBuf]>,
    file_set: Option<&FxHashSet<String>>,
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

    // Compute candidate directories once, outside the pattern loop.
    // When a pre-discovered file list is available, derive candidates from
    // paths ending in `package.json` — this avoids the recursive directory
    // walk entirely. Otherwise fall back to `walk_dirs`.
    let candidates = match known_files {
        Some(files) => candidate_dirs_from_files(files),
        None => walk_dirs(root, vfs),
    };

    let match_opts = glob::MatchOptions {
        case_sensitive: true,
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };

    // Collect all candidate directories that match any positive pattern and
    // are not excluded. Then resolve PackageJson + source entry in parallel.
    let mut filtered_candidates: Vec<PathBuf> = Vec::new();
    for pattern in patterns {
        if pattern.starts_with('!') {
            continue;
        }
        let glob_pattern = format!("{}/{}", root.display(), pattern);
        let compiled = glob::Pattern::new(&glob_pattern).map_err(|e| {
            let mut bag = DiagnosticBag::new();
            bag.push(Diagnostic::new(
                ErrorCode::WorkspaceDiscoveryFailed,
                format!("invalid glob pattern '{}': {}", pattern, e),
            ));
            bag
        })?;

        for entry in &candidates {
            if !compiled.matches_path_with(entry, match_opts) {
                continue;
            }
            if exclusions.iter().any(|ex| ex.matches_path(entry)) {
                continue;
            }
            filtered_candidates.push(entry.clone());
        }
    }

    // Deduplicate candidates that matched multiple patterns.
    filtered_candidates.sort_unstable();
    filtered_candidates.dedup();

    // Read PackageJson and probe source entries in parallel using rayon.
    // Each candidate directory is independent, so no synchronisation is needed.
    // When file_set is available, use probe_source_entry_from_set for O(1)
    // in-memory lookups instead of VFS is_file() calls.
    let mut discovered: Vec<WorkspacePackage> = filtered_candidates
        .par_iter()
        .filter_map(|entry| {
            let pkg_json_path = entry.join("package.json");
            let pkg = PackageJson::from_path(&pkg_json_path, vfs).ok()?;
            let name = pkg.name.clone()?;
            let source_entry = pkg.source_entry_point().or_else(|| {
                if let Some(fs) = file_set {
                    // Derive root-relative package dir for set-based probing.
                    let pkg_dir_relative = entry
                        .strip_prefix(root)
                        .ok()
                        .map(|rel| {
                            rel.components()
                                .map(|c| c.as_os_str().to_string_lossy())
                                .collect::<Vec<_>>()
                                .join("/")
                        })
                        .unwrap_or_default();
                    probe_source_entry_from_set(&pkg_dir_relative, fs)
                } else {
                    probe_source_entry(entry, vfs)
                }
            });
            Some(WorkspacePackage {
                name,
                path: entry.clone(),
                main_entry: pkg.main.clone(),
                source_entry,
            })
        })
        .collect();

    // Sort for deterministic output order.
    discovered.sort_by(|a, b| a.path.cmp(&b.path));
    packages.extend(discovered);

    Ok(packages)
}

/// Derives candidate package directories from a pre-discovered file list.
///
/// Filters `files` for paths whose file name is `package.json` and returns
/// the parent directory of each. Deduplicates via [`HashSet`] to avoid
/// processing the same directory twice when multiple files share a parent.
///
/// This replaces the recursive [`walk_dirs`] traversal when a file list
/// is already available from the discovery phase, eliminating all directory
/// walking I/O.
fn candidate_dirs_from_files(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut dirs = Vec::new();
    for file in files {
        if file.file_name().and_then(|n| n.to_str()) == Some("package.json") {
            if let Some(parent) = file.parent() {
                if seen.insert(parent.to_path_buf()) {
                    dirs.push(parent.to_path_buf());
                }
            }
        }
    }
    dirs
}

/// Builds a [`Gitignore`] matcher from the `.gitignore` file at `root`,
/// reading its content through the VFS so that in-memory tests work.
///
/// Returns an empty matcher (matches nothing) when the file is missing
/// or unreadable — the walk then degrades to visiting every directory.
fn build_gitignore(root: &Path, vfs: &dyn Vfs) -> Gitignore {
    let gitignore_path = root.join(".gitignore");
    let content = match vfs.read_to_string(&gitignore_path) {
        Ok(c) => c,
        Err(_) => return Gitignore::empty(),
    };
    let mut builder = GitignoreBuilder::new(root);
    for line in content.lines() {
        // add_line errors are non-fatal (malformed patterns); skip them.
        let _ = builder.add_line(Some(gitignore_path.clone()), line);
    }
    builder.build().unwrap_or_else(|_| Gitignore::empty())
}

/// Recursively walks all directories under `root` using the VFS,
/// skipping `.git` unconditionally and any directory matched by the
/// root `.gitignore`.
///
/// Returns a flat list of all directory paths reachable from `root`,
/// excluding ignored subtrees that can never contain workspace packages.
/// Used by [`expand_workspace_globs`] to enumerate candidate
/// directories for glob matching.
fn walk_dirs(root: &Path, vfs: &dyn Vfs) -> Vec<std::path::PathBuf> {
    let gitignore = build_gitignore(root, vfs);
    let mut result = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Ok(children) = vfs.read_dir(&dir) {
            for child in children {
                if vfs.is_dir(&child) {
                    // Always skip .git — it is never a workspace package.
                    let is_dot_git = child
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|name| name == ".git");
                    if is_dot_git {
                        continue;
                    }
                    // Skip directories matched by .gitignore (is_dir=true).
                    if gitignore
                        .matched_path_or_any_parents(&child, true /* is_dir */)
                        .is_ignore()
                    {
                        continue;
                    }
                    result.push(child.clone());
                    stack.push(child);
                }
            }
        }
    }
    result
}
