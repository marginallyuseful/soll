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

use crate::error::DiscoveryError;
use crate::filter::apply_filters;
use crate::traits::SourceDiscovery;
use crate::types::{DiscoveryMode, DiscoveryOptions, SourceSnapshot};

/// Git-based source discovery using the repository index and working tree.
///
/// Uses `gix` (gitoxide) to read the git index for tracked files, and
/// `git ls-files --others --exclude-standard` for untracked file detection.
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
    /// Returns a [`SourceSnapshot`] with `changed_files: None` because this mode
    /// only enumerates tracked files without diff information.
    fn discover_tracked(
        &self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        let files = self.collect_tracked_files(root)?;
        let filtered = apply_filters(files, root, options);
        let changed_files = self.maybe_compute_changed(root, options)?;

        Ok(SourceSnapshot {
            all_files: filtered,
            changed_files,
        })
    }

    /// Discover all files visible to the developer: tracked + untracked non-ignored.
    ///
    /// Combines tracked files from the git index with untracked non-ignored files
    /// detected via `git ls-files --others --exclude-standard`. The two sets are
    /// deduplicated so that files appearing in both (e.g. staged but also present
    /// on disk) appear exactly once. Extension and exclude filters are applied
    /// after the union.
    fn discover_all(
        &self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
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
        let changed_files = self.maybe_compute_changed(root, options)?;

        Ok(SourceSnapshot {
            all_files: filtered,
            changed_files,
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

    /// Compute files changed between a base ref and HEAD.
    ///
    /// Runs `git diff --name-only <base_ref> HEAD` as a subprocess for reliability.
    /// Returns absolute paths filtered by the same extension/exclude rules as the
    /// main file list. Returns [`DiscoveryError::InvalidBaseRef`] if the ref cannot
    /// be resolved.
    fn compute_changed(
        &self,
        root: &Path,
        base_ref: &str,
        options: &DiscoveryOptions,
    ) -> Result<Vec<PathBuf>, DiscoveryError> {
        let output = Command::new("git")
            .args(["diff", "--name-only", base_ref, "HEAD"])
            .current_dir(root)
            .output()?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(DiscoveryError::InvalidBaseRef {
                ref_name: base_ref.to_string(),
                reason: stderr.trim().to_string(),
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let files: Vec<PathBuf> = stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| root.join(line))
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
