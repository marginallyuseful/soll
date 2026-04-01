//! The core discovery trait that all source discovery strategies implement.
//!
//! [`SourceDiscovery`] defines the contract between the caller (CLI, napi) and
//! any file-listing backend (explicit file lists, git-based discovery, etc.).

use std::path::Path;

use crate::{DiscoveryError, DiscoveryOptions, SourceSnapshot};

/// The core discovery contract: given a project root and options, return
/// a snapshot of which source files exist and which have changed.
///
/// Implementations include:
/// - [`crate::ExplicitSources`] — pass-through for user-provided file lists
/// - `GitSourceDiscovery` (future) — automatic discovery via git
pub trait SourceDiscovery {
    /// Discover source files and optionally changed files.
    ///
    /// `root` is the project root directory; all returned paths should be
    /// absolute or relative to this root depending on the implementation.
    /// `options` controls filtering (extensions, excludes) and change detection.
    fn discover(
        &self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError>;
}
