//! Git-based source discovery using the repository index and status.
//!
//! [`GitSourceDiscovery`] reads the git index via `gix` (gitoxide) for
//! in-process git operations — no process spawning, no `git` binary
//! dependency. This is the default discoverer used when no explicit
//! file list is provided.
//!
//! # Modes
//!
//! - [`DiscoveryMode::GitTracked`] — only files in the git index
//!   (equivalent to `git ls-files`)
//! - [`DiscoveryMode::GitAll`] — tracked + modified + untracked
//!   (future: DISC-004)
//! - [`DiscoveryMode::Auto`] — delegates to `GitTracked` in CI,
//!   `GitAll` locally (future: DISC-004)

use std::path::{Path, PathBuf};

use crate::error::DiscoveryError;
use crate::filter::apply_filters;
use crate::traits::SourceDiscovery;
use crate::types::{DiscoveryMode, DiscoveryOptions, SourceSnapshot};

/// Git-based source discovery using the repository index.
///
/// Uses `gix` (gitoxide) for in-process git operations — no process spawning,
/// no `git` binary dependency. Construct via [`GitSourceDiscovery::new`] and
/// call [`SourceDiscovery::discover`] with the desired [`DiscoveryOptions`].
///
/// Currently supports [`DiscoveryMode::GitTracked`]; other modes delegate to
/// tracked-only behavior until DISC-004/005 extend them.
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
            // All modes currently delegate to tracked-only.
            // DISC-004 will extend GitAll and Auto to include untracked/modified files.
            DiscoveryMode::GitTracked | DiscoveryMode::Auto | DiscoveryMode::GitAll => {
                self.discover_tracked(root, options)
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

        let filtered = apply_filters(files, root, options);

        Ok(SourceSnapshot {
            all_files: filtered,
            changed_files: None,
        })
    }
}
