//! Internal filter helpers for narrowing discovered file sets.
//!
//! These helpers apply extension and exclude filters from [`DiscoveryOptions`]
//! to a list of paths. They are used by all [`SourceDiscovery`] implementations
//! to ensure consistent filtering behavior.

use std::path::{Path, PathBuf};

use crate::DiscoveryOptions;

/// Filter files to only include those with matching extensions.
///
/// Extensions are matched case-insensitively without the leading dot.
/// Files without extensions are excluded when a filter is active.
pub(crate) fn filter_by_extensions(files: Vec<PathBuf>, extensions: &[String]) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    let ext_lower = ext.to_ascii_lowercase();
                    extensions
                        .iter()
                        .any(|allowed| allowed.to_ascii_lowercase() == ext_lower)
                })
        })
        .collect()
}

/// Filter out files whose root-relative path starts with any excluded prefix.
///
/// Each exclude entry is treated as a path prefix. A file is excluded when its
/// path relative to `root` starts with any of the given prefixes. Files that
/// cannot be made relative to `root` are kept (they are outside the project
/// and cannot match any exclude pattern).
pub(crate) fn filter_by_excludes(
    files: Vec<PathBuf>,
    root: &Path,
    excludes: &[String],
) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|path| {
            let relative = path.strip_prefix(root).unwrap_or(path);
            let rel_str = relative.to_string_lossy();
            !excludes.iter().any(|prefix| rel_str.starts_with(prefix))
        })
        .collect()
}

/// Apply all active filters from options (extensions + excludes).
///
/// This is the single entry point that [`SourceDiscovery`] implementations call
/// to apply both extension filtering and exclude filtering in one step.
pub(crate) fn apply_filters(
    files: Vec<PathBuf>,
    root: &Path,
    options: &DiscoveryOptions,
) -> Vec<PathBuf> {
    let filtered = if let Some(ref extensions) = options.extensions {
        filter_by_extensions(files, extensions)
    } else {
        files
    };

    if options.exclude.is_empty() {
        filtered
    } else {
        filter_by_excludes(filtered, root, &options.exclude)
    }
}
