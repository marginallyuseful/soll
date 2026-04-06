//! Git-based source discovery using the repository index and working tree.
//!
//! [`GitSourceDiscovery`] reads the git index via `gix` (gitoxide) for
//! tracked files and uses `git ls-files` for untracked file detection.
//! This is the default discoverer used when no explicit file list is provided.
//!
//! # Modes
//!
//! - [`DiscoveryMode::GitTracked`] — only files in the git index
//!   (equivalent to `git ls-files`)
//! - [`DiscoveryMode::GitAll`] — tracked files from the index plus
//!   untracked non-ignored files from the working tree, deduplicated
//! - [`DiscoveryMode::Auto`] — delegates to `GitTracked` in CI,
//!   `GitAll` locally (based on [`crate::ci::is_ci`])

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::error::DiscoveryError;
use crate::filter::apply_filters;
use crate::traits::SourceDiscovery;
use crate::types::{DiscoveryMode, DiscoveryOptions, SourceSnapshot};

/// Git-based source discovery using the repository index and working tree.
///
/// Uses `gix` (gitoxide) to read the git index for tracked files, and
/// `git ls-files --others --exclude-standard` for untracked file detection.
/// Change detection uses in-process gix tree diff (no subprocess).
/// Construct via [`GitSourceDiscovery::new`] and call
/// [`SourceDiscovery::discover`] with the desired [`DiscoveryOptions`].
pub struct GitSourceDiscovery;

impl GitSourceDiscovery {
    /// Create a new git-based discoverer.
    ///
    /// The struct is stateless — all configuration comes from the
    /// [`DiscoveryOptions`] passed to [`SourceDiscovery::discover`].
    pub fn new() -> Self {
        Self
    }
}

impl Default for GitSourceDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl SourceDiscovery for GitSourceDiscovery {
    fn discover(
        &self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        match options.mode {
            DiscoveryMode::GitTracked => self.discover_tracked(root, options),
            DiscoveryMode::GitAll => self.discover_all(root, options),
            DiscoveryMode::Auto => {
                if crate::ci::is_ci() {
                    self.discover_tracked(root, options)
                } else {
                    self.discover_all(root, options)
                }
            }
        }
    }
}

impl GitSourceDiscovery {
    /// Discover all files tracked in the git index.
    ///
    /// Opens the repository at `root`, reads its index, collects entry paths as
    /// absolute paths, then applies extension and exclude filters from `options`.
    fn discover_tracked(
        &self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        let listing_start = Instant::now();
        let files = self.collect_tracked_files(root)?;
        let filtered = apply_filters(files, root, options);
        let listing_ms = listing_start.elapsed().as_millis() as u64;

        let diff_start = Instant::now();
        let changed_files = self.maybe_compute_changed(root, options)?;
        let diff_ms = diff_start.elapsed().as_millis() as u64;

        Ok(SourceSnapshot {
            all_files: filtered,
            changed_files,
            listing_ms,
            diff_ms,
        })
    }

    /// Discover all files visible to the developer: tracked + untracked non-ignored.
    ///
    /// Combines tracked files from the git index with untracked non-ignored files
    /// detected via `git ls-files --others --exclude-standard`. The two sets are
    /// deduplicated so that files appearing in both appear exactly once.
    fn discover_all(
        &self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        let listing_start = Instant::now();
        let tracked = self.collect_tracked_files(root)?;
        let untracked = self.collect_untracked_files(root)?;

        // Deduplicate using a HashSet of absolute paths.
        let mut seen: HashSet<PathBuf> = HashSet::with_capacity(tracked.len() + untracked.len());
        let mut files: Vec<PathBuf> = Vec::with_capacity(tracked.len() + untracked.len());

        for path in tracked.into_iter().chain(untracked) {
            if seen.insert(path.clone()) {
                files.push(path);
            }
        }

        let filtered = apply_filters(files, root, options);
        let listing_ms = listing_start.elapsed().as_millis() as u64;

        let diff_start = Instant::now();
        let changed_files = self.maybe_compute_changed(root, options)?;
        let diff_ms = diff_start.elapsed().as_millis() as u64;

        Ok(SourceSnapshot {
            all_files: filtered,
            changed_files,
            listing_ms,
            diff_ms,
        })
    }

    /// Compute changed files if `options.base_ref` is provided, otherwise return `None`.
    fn maybe_compute_changed(
        &self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<Option<Vec<PathBuf>>, DiscoveryError> {
        match &options.base_ref {
            Some(base_ref) => Ok(Some(self.compute_changed(root, base_ref, options)?)),
            None => Ok(None),
        }
    }

    /// Compute files changed between a base ref and HEAD using in-process gix tree diff.
    ///
    /// Resolves both refs to their commit trees and uses the low-level
    /// [`gix_diff::tree`] API to walk changes by OID comparison only — no blob
    /// diffing, no rename tracking. This avoids the ~150ms overhead of spawning
    /// a `git diff` subprocess.
    ///
    /// Returns absolute paths filtered by the same extension/exclude rules as the
    /// main file list. Returns [`DiscoveryError::InvalidBaseRef`] if the ref cannot
    /// be resolved.
    fn compute_changed(
        &self,
        root: &Path,
        base_ref: &str,
        options: &DiscoveryOptions,
    ) -> Result<Vec<PathBuf>, DiscoveryError> {
        let repo = gix::open(root).map_err(|e| DiscoveryError::Git(Box::new(e)))?;

        // Resolve base ref and HEAD to tree objects.
        let base_id = repo
            .rev_parse_single(base_ref)
            .map_err(|_| DiscoveryError::InvalidBaseRef {
                ref_name: base_ref.to_string(),
                reason: format!("cannot resolve '{base_ref}'"),
            })?
            .detach();

        let head_id = repo
            .rev_parse_single("HEAD")
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?
            .detach();

        let base_tree = repo
            .find_object(base_id)
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?
            .peel_to_tree()
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?;

        let head_tree = repo
            .find_object(head_id)
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?
            .peel_to_tree()
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?;

        // Low-level tree diff: compares entries by OID only, no blob diffing.
        let mut recorder = gix_diff::tree::Recorder::default();
        gix_diff::tree(
            gix_object::TreeRefIter::from_bytes(&base_tree.data),
            gix_object::TreeRefIter::from_bytes(&head_tree.data),
            gix_diff::tree::State::default(),
            &repo.objects,
            &mut recorder,
        )
        .map_err(|e| DiscoveryError::Git(Box::new(e)))?;

        // Collect non-tree changes as absolute paths.
        use gix_diff::tree::recorder::Change as RecChange;
        let files: Vec<PathBuf> = recorder
            .records
            .iter()
            .filter_map(|change| {
                let (path, mode) = match change {
                    RecChange::Addition {
                        path, entry_mode, ..
                    } => (path, entry_mode),
                    RecChange::Deletion {
                        path, entry_mode, ..
                    } => (path, entry_mode),
                    RecChange::Modification {
                        path, entry_mode, ..
                    } => (path, entry_mode),
                };
                // Skip tree (directory) entries — only collect file-level changes.
                if mode.is_tree() {
                    return None;
                }
                let rel = gix::path::from_bstr(gix::bstr::BStr::new(path.as_slice()));
                Some(root.join(rel))
            })
            .collect();

        Ok(apply_filters(files, root, options))
    }

    /// Collect tracked files from the git index.
    ///
    /// Opens the repository at `root` via `gix`, reads the index, and returns
    /// absolute paths for all entries. This is the shared building block for
    /// both [`Self::discover_tracked`] and [`Self::discover_all`].
    fn collect_tracked_files(&self, root: &Path) -> Result<Vec<PathBuf>, DiscoveryError> {
        let repo = gix::open(root).map_err(|e| DiscoveryError::Git(Box::new(e)))?;

        let index = repo
            .index_or_empty()
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?;

        let mut files: Vec<PathBuf> = Vec::with_capacity(index.entries().len());
        for entry in index.entries() {
            let path_bstr = entry.path(&index);
            let rel_path = PathBuf::from(path_bstr.to_string());
            files.push(root.join(rel_path));
        }

        Ok(files)
    }

    /// Finds the git repository root from any directory within a repo.
    ///
    /// Opens the repository via `gix::discover` which walks up the directory
    /// tree to find the `.git` directory, then returns the canonicalized
    /// working directory path. Returns [`DiscoveryError::Git`] if the
    /// directory is not inside a git repository.
    pub fn find_git_root(dir: &Path) -> Result<PathBuf, DiscoveryError> {
        let repo = gix::discover(dir).map_err(|e| DiscoveryError::Git(Box::new(e)))?;
        let work_dir = repo
            .work_dir()
            .ok_or_else(|| DiscoveryError::Git("bare repository has no working directory".into()))?
            .to_path_buf();
        std::fs::canonicalize(&work_dir).map_err(DiscoveryError::Io)
    }

    /// Detects the default branch of the repository (`main` or `master`).
    ///
    /// Checks local branch refs — returns `"main"` if it exists, otherwise
    /// falls back to `"master"`.
    pub fn detect_default_branch(root: &Path) -> Result<String, DiscoveryError> {
        let repo = gix::open(root).map_err(|e| DiscoveryError::Git(Box::new(e)))?;
        if repo.find_reference("refs/heads/main").is_ok() {
            return Ok("main".to_string());
        }
        Ok("master".to_string())
    }

    /// Computes the merge-base (common ancestor) between HEAD and a branch.
    ///
    /// Uses `git merge-base HEAD <branch>` subprocess because the gix
    /// merge-base API is complex and version-sensitive.
    pub fn compute_merge_base(root: &Path, branch: &str) -> Result<String, DiscoveryError> {
        let output = Command::new("git")
            .args(["merge-base", "HEAD", branch])
            .current_dir(root)
            .output()?;
        if !output.status.success() {
            return Err(DiscoveryError::InvalidBaseRef {
                ref_name: branch.to_string(),
                reason: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// Collects uncommitted changes (staged + unstaged) relative to HEAD.
    ///
    /// Runs `git diff --name-only HEAD` subprocess and returns absolute paths.
    fn collect_uncommitted_changes(root: &Path) -> Result<Vec<PathBuf>, DiscoveryError> {
        let output = Command::new("git")
            .args(["diff", "--name-only", "HEAD"])
            .current_dir(root)
            .output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(DiscoveryError::Git(
                format!("git diff failed: {stderr}").into(),
            ));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| root.join(line))
            .collect())
    }

    /// Computes all changed files: committed since merge-base + uncommitted + untracked.
    ///
    /// Auto-detects the default branch if `base_branch` is `None`. Combines:
    /// 1. Committed changes between merge-base and HEAD (gix tree diff)
    /// 2. Uncommitted changes (staged + unstaged vs HEAD)
    /// 3. Untracked non-ignored files
    ///
    /// Returns deduplicated absolute paths.
    pub fn compute_all_changes(
        root: &Path,
        base_branch: Option<&str>,
    ) -> Result<Vec<PathBuf>, DiscoveryError> {
        let branch = match base_branch {
            Some(b) => b.to_string(),
            None => Self::detect_default_branch(root)?,
        };

        let mut seen = HashSet::new();
        let mut files = Vec::new();

        // 1. Committed changes since merge-base (may fail on initial commit)
        if let Ok(merge_base) = Self::compute_merge_base(root, &branch) {
            let discoverer = Self::new();
            let options = DiscoveryOptions {
                base_ref: Some(merge_base),
                ..Default::default()
            };
            if let Ok(Some(committed)) = discoverer.maybe_compute_changed(root, &options) {
                for path in committed {
                    if seen.insert(path.clone()) {
                        files.push(path);
                    }
                }
            }
        }

        // 2. Uncommitted changes (staged + unstaged)
        if let Ok(uncommitted) = Self::collect_uncommitted_changes(root) {
            for path in uncommitted {
                if seen.insert(path.clone()) {
                    files.push(path);
                }
            }
        }

        // 3. Untracked files
        let discoverer = Self::new();
        if let Ok(untracked) = discoverer.collect_untracked_files(root) {
            for path in untracked {
                if seen.insert(path.clone()) {
                    files.push(path);
                }
            }
        }

        Ok(files)
    }

    /// Collect untracked, non-ignored files from the working tree.
    ///
    /// Runs `git ls-files --others --exclude-standard` as a subprocess because
    /// the gix status API is complex and version-sensitive. This reliably
    /// respects `.gitignore` rules and returns only files the developer has
    /// created but not yet staged or committed.
    fn collect_untracked_files(&self, root: &Path) -> Result<Vec<PathBuf>, DiscoveryError> {
        let output = Command::new("git")
            .args(["ls-files", "--others", "--exclude-standard"])
            .current_dir(root)
            .output()?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(DiscoveryError::Git(
                format!("git ls-files failed: {stderr}").into(),
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let files = stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| root.join(line))
            .collect();

        Ok(files)
    }
}
