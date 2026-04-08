//! The core discovery trait that all source discovery strategies implement.
//!
//! [`SourceDiscovery`] defines the contract between the caller (CLI, napi) and
//! any file-listing backend (explicit file lists, git-based discovery, etc.).

use std::path::Path;

use crate::{DiscoveryError, DiscoveryOptions, SourceSnapshot};

/// The core discovery contract: given a project root and options, return
/// a snapshot of which source files exist and which have changed.
///
/// The trait takes `&mut self` so that stateful implementations (such as
/// [`crate::GitSourceDiscovery`]) can cache expensive resources — like an
/// opened repository handle or a parsed git index — across repeated calls
/// without re-initialising them from scratch every time.
///
/// Implementations include:
/// - [`crate::ExplicitSources`] — pass-through for user-provided file lists
/// - [`crate::GitSourceDiscovery`] — automatic discovery via git with cached index
pub trait SourceDiscovery {
    /// Discover source files and optionally changed files.
    ///
    /// `root` is the project root directory; all returned paths should be
    /// absolute or relative to this root depending on the implementation.
    /// `options` controls filtering (extensions, excludes) and change detection.
    fn discover(
        &mut self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError>;
}
