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
/// All filesystem access goes through the provided [`Vfs`] trait object,
/// enabling fully in-memory testing without touching the real disk.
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
        let compiled = glob::Pattern::new(&glob_pattern).map_err(|e| {
            let mut bag = DiagnosticBag::new();
            bag.push(Diagnostic::new(
                ErrorCode::WorkspaceDiscoveryFailed,
                format!("invalid glob pattern '{}': {}", pattern, e),
            ));
            bag
        })?;

        let match_opts = glob::MatchOptions {
            case_sensitive: true,
            require_literal_separator: true,
            require_literal_leading_dot: false,
        };

        let candidates = walk_dirs(root, vfs);
        for entry in candidates {
            if !compiled.matches_path_with(&entry, match_opts) {
                continue;
            }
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
