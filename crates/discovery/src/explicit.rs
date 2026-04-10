//! Pass-through discovery using caller-provided file lists.
//!
//! [`ExplicitSources`] is the escape hatch for when file discovery should be
//! skipped entirely — the caller already knows which files to analyze (e.g.,
//! via `--files` on the CLI or an IDE integration that tracks open files).

use std::path::{Path, PathBuf};

use crate::filter::apply_filters;
use crate::traits::SourceDiscovery;
use crate::{DiscoveryError, DiscoveryOptions, SourceSnapshot};

/// Pass-through SourceDiscovery that uses a caller-provided file list.
///
/// This is the escape hatch: when users pass explicit `--files` or include lists,
/// discovery is skipped and these files are used directly. Extension and exclude
/// filters from [`DiscoveryOptions`] are still applied so that downstream
/// consumers get a consistently filtered snapshot.
pub struct ExplicitSources {
    /// The caller-provided list of source files.
    files: Vec<PathBuf>,
    /// An optional set of changed files within the source list.
    changed: Option<Vec<PathBuf>>,
}

impl ExplicitSources {
    /// Create from an explicit list of source file paths.
    ///
    /// The paths are stored as-is and will be filtered through the
    /// [`DiscoveryOptions`] when [`SourceDiscovery::discover`] is called.
    /// No changed files are set by default — use [`Self::with_changed`] to add them.
    pub fn new(files: Vec<PathBuf>) -> Self {
        Self {
            files,
            changed: None,
        }
    }

    /// Add an explicit set of changed files.
    ///
    /// Returns `self` for builder-style chaining. The changed files will be
    /// filtered through the same extension and exclude rules as the main
    /// file list when [`SourceDiscovery::discover`] is called.
    pub fn with_changed(mut self, changed: Vec<PathBuf>) -> Self {
        self.changed = Some(changed);
        self
    }
}

impl SourceDiscovery for ExplicitSources {
    fn discover(
        &mut self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        let all_files = apply_filters(self.files.clone(), root, options);

        let changed_files = self
            .changed
            .as_ref()
            .map(|changed| apply_filters(changed.clone(), root, options));

        Ok(SourceSnapshot {
            all_files,
            changed_files,
            listing_ms: 0,
            diff_ms: 0,
            git_index: None,
        })
    }
}
