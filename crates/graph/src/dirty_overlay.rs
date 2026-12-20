//! Eligibility of an uncommitted edit for the overlay on the cached graph.
//!
//! The overlay reuses the cached graph of HEAD when every dirty path is a
//! modified tracked source file that no collector reads as configuration.
//! The checks here decide whether one dirty path may take part. A path that
//! fails keeps the full rebuild.

use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::path::RootRelativePath;
use soll_facts::custom::registry::FactCollectorRegistry;

const SOURCE_EXTENSIONS: &[&str] = &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];

fn has_source_extension(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, extension)| SOURCE_EXTENSIONS.contains(&extension))
}

/// Reason that the build did not take the overlay path for an uncommitted edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayFallback {
    /// A dirty path is not in the set of changed paths.
    DirtyOutsideChanged,
    /// A generated plugin is active.
    GeneratedPlugin,
    /// The manifest of HEAD has no usable graph.
    NoCachedGraph,
    /// The stored OID snapshot differs from the index at a path that is not dirty.
    OidSnapshot,
    /// A collector claims a dirty path, or the cached graph has a config annotation for it.
    ConfigInput,
    /// A dirty path is not a tracked, regular JavaScript or TypeScript file.
    NotSourceEdit,
    /// The key of the cached graph does not match the current inputs.
    GraphKey,
}

impl OverlayFallback {
    /// Returns the name that the timing output uses for this reason.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DirtyOutsideChanged => "dirty-outside-changed",
            Self::GeneratedPlugin => "generated-plugin",
            Self::NoCachedGraph => "no-cached-graph",
            Self::OidSnapshot => "oid-snapshot",
            Self::ConfigInput => "config-input",
            Self::NotSourceEdit => "not-source-edit",
            Self::GraphKey => "graph-key",
        }
    }
}

/// What a caller asks of the overlay path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayPolicy {
    /// The build keeps the full rebuild and reports no reason.
    Disabled,
    /// The build keeps the full rebuild and reports the reason.
    Blocked(OverlayFallback),
    /// The build may take the overlay path. The seeds are the root-relative
    /// paths that the caller seeds its closure with.
    Seeds(FxHashSet<String>),
}

/// Returns the reason that the edit of `path` cannot use the overlay, or
/// `None` when it can.
///
/// The path must be in `file_set`, be a regular file on disk and have a
/// JavaScript or TypeScript extension. No registered collector may claim it
/// through a file filter. The caller checks the cross-file annotations of the
/// cached graph with [`FactCollectorRegistry::cross_file_annotation_keys`].
pub fn overlay_edit_blocker(
    root: &Path,
    file_set: &FxHashSet<String>,
    collectors: &FactCollectorRegistry,
    path: &str,
) -> Option<OverlayFallback> {
    let is_regular_file = std::fs::symlink_metadata(root.join(path))
        .map(|metadata| metadata.file_type().is_file())
        .unwrap_or(false);
    if !file_set.contains(path) || !has_source_extension(path) || !is_regular_file {
        return Some(OverlayFallback::NotSourceEdit);
    }
    collectors
        .claims_path(&RootRelativePath::new(path))
        .then_some(OverlayFallback::ConfigInput)
}
