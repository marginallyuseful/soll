//! Internal filter helpers for narrowing discovered file sets.
//!
//! These helpers apply extension and exclude filters from [`DiscoveryOptions`]
//! to a list of paths. They are used by all [`SourceDiscovery`] implementations
//! to ensure consistent filtering behavior.
//!
//! All entry points that accept a `(Vec<PathBuf>, Vec<String>)` pair keep the
//! two lists index-aligned so that `all_files[i]` and `all_files_relative[i]`
//! always refer to the same file after filtering.

use std::path::{Path, PathBuf};

use crate::DiscoveryOptions;

/// Returns `true` when `path` has an extension matching one of `extensions`.
///
/// Extensions are compared case-insensitively without the leading dot. Returns
/// `false` when the path has no extension or `extensions` is empty.
#[inline]
fn matches_extension(path: &Path, extensions: &[String]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            let ext_lower = ext.to_ascii_lowercase();
            extensions
                .iter()
                .any(|allowed| allowed.to_ascii_lowercase() == ext_lower)
        })
}

/// Returns `true` when `rel` does **not** start with any of the excluded prefixes.
///
/// `rel` is the root-relative path string already computed by the caller, so
/// no additional `strip_prefix` work is needed here.
#[inline]
fn not_excluded(rel: &str, excludes: &[String]) -> bool {
    !excludes.iter().any(|prefix| rel.starts_with(prefix))
}

/// Filter files to only include those with matching extensions, keeping both
/// the absolute paths and their pre-computed relative strings in sync.
///
/// Extensions are matched case-insensitively without the leading dot.
/// Files without extensions are excluded when a filter is active.
pub(crate) fn filter_by_extensions(
    files: Vec<PathBuf>,
    relatives: Vec<String>,
    extensions: &[String],
) -> (Vec<PathBuf>, Vec<String>) {
    files
        .into_iter()
        .zip(relatives)
        .filter(|(path, _rel)| matches_extension(path, extensions))
        .unzip()
}

/// Filter out files whose root-relative path starts with any excluded prefix,
/// keeping both the absolute paths and their pre-computed relative strings in sync.
///
/// Each exclude entry is treated as a path prefix. A file is excluded when its
/// pre-computed relative string starts with any of the given prefixes.
pub(crate) fn filter_by_excludes(
    files: Vec<PathBuf>,
    relatives: Vec<String>,
    excludes: &[String],
) -> (Vec<PathBuf>, Vec<String>) {
    files
        .into_iter()
        .zip(relatives)
        .filter(|(_path, rel)| not_excluded(rel, excludes))
        .unzip()
}

/// Apply all active filters from options (extensions + excludes), keeping both
/// the absolute paths and their pre-computed relative strings in sync.
///
/// This is the single entry point that [`SourceDiscovery`] implementations call
/// to apply both extension filtering and exclude filtering in one step.
/// The returned pair has 1:1 index alignment between absolute paths and relative strings.
pub(crate) fn apply_filters(
    files: Vec<PathBuf>,
    relatives: Vec<String>,
    _root: &Path,
    options: &DiscoveryOptions,
) -> (Vec<PathBuf>, Vec<String>) {
    let (filtered_files, filtered_rels) = if let Some(ref extensions) = options.extensions {
        filter_by_extensions(files, relatives, extensions)
    } else {
        (files, relatives)
    };

    if options.exclude.is_empty() {
        (filtered_files, filtered_rels)
    } else {
        filter_by_excludes(filtered_files, filtered_rels, &options.exclude)
    }
}

/// Apply all active filters from options to an absolute-path-only list.
///
/// Used for the `changed_files` list and other path lists that do not have
/// pre-computed relative counterparts. The root-relative string is derived
/// on the fly from each path so the same [`matches_extension`] and
/// [`not_excluded`] predicates can be reused without duplication.
/// Returns only the filtered absolute paths.
pub(crate) fn apply_filters_paths_only(
    files: Vec<PathBuf>,
    root: &Path,
    options: &DiscoveryOptions,
) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|path| {
            if let Some(ref extensions) = options.extensions {
                if !matches_extension(path, extensions) {
                    return false;
                }
            }
            if !options.exclude.is_empty() {
                let relative = path.strip_prefix(root).unwrap_or(path);
                let rel_str = relative.to_string_lossy();
                if !not_excluded(&rel_str, &options.exclude) {
                    return false;
                }
            }
            true
        })
        .collect()
}
