//! Eligibility of an uncommitted edit for the overlay on the cached graph.
//!
//! The overlay reuses the cached graph of HEAD when every dirty path is a
//! modified tracked source file that no collector reads as configuration.
//! The checks here decide whether one dirty path may take part. A path that
//! fails keeps the full rebuild.

use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::path::RootRelativePath;
use soll_facts::custom::bun_config::BUN_CONFIG;
use soll_facts::custom::jest_config::JEST_CONFIG;
use soll_facts::custom::playwright_config::{PLAYWRIGHT_CONFIG_KEY, PLAYWRIGHT_SETUP_KEY};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::custom::tsconfig_dep::{TSCONFIG_DEP_KEY, TSCONFIG_EXTENDS_KEY};
use soll_facts::custom::vitest_config::{VITEST_CONFIG, VITEST_WORKSPACE};

use crate::reducer::builtins::vitest_config::VITEST_ALIASES;

const SOURCE_EXTENSIONS: &[&str] = &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];

/// Names of the node annotations that a collector or a reducer writes for a
/// file that it reads as configuration.
///
/// The list leaves out `vite_config` and `css_pipeline_config`. Their
/// collectors set the marker on every file that the pipeline parses, so the
/// marker does not tell a config file from a source file. A file filter claims
/// these two kinds of file instead.
///
/// The generated-file keys are plain strings, because the plugin crate that
/// owns them depends on this crate. A test in the plugin crate compares them
/// with the keys of the plugin.
pub const CONFIG_ANNOTATION_KEYS: &[&str] = &[
    JEST_CONFIG.name,
    VITEST_CONFIG.name,
    VITEST_WORKSPACE.name,
    VITEST_ALIASES.name,
    BUN_CONFIG.name,
    PLAYWRIGHT_CONFIG_KEY.name,
    PLAYWRIGHT_SETUP_KEY.name,
    TSCONFIG_DEP_KEY.name,
    TSCONFIG_EXTENDS_KEY.name,
    "generated",
    "generated_header",
    "generated-output",
];

/// Returns `true` when `key` is the name of a config annotation.
pub fn is_config_annotation(key: &str) -> bool {
    CONFIG_ANNOTATION_KEYS.contains(&key)
}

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
/// through a file filter. The caller checks the config annotations of the
/// cached graph with [`is_config_annotation`].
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
