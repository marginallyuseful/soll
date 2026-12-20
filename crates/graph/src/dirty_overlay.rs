//! Eligibility of an uncommitted edit for the overlay on the cached graph.
//!
//! The overlay reuses the cached graph of HEAD when every dirty path is a
//! modified tracked source file. The checks here decide whether one dirty
//! path may take part. A path that fails keeps the full rebuild.

use std::path::Path;

use rustc_hash::FxHashSet;

const SOURCE_EXTENSIONS: &[&str] = &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];

const CONFIG_STEM_PREFIXES: &[&str] = &[
    "jest",
    "vitest",
    "vite",
    "playwright",
    "postcss",
    "tailwind",
    "bun",
    "global-setup",
    "global-teardown",
];

const CONFIG_STEM_PARTS: &[&str] = &[".config", "preset", "setup", "workspace"];

/// Returns `true` when `path` has the name of a file that a reducer or a
/// collector reads as configuration.
///
/// The check matches by name only: data files (`json`, `jsonc`, `toml`,
/// `yaml`, `yml`, lockfiles), tsconfig and jsconfig files, Bazel files,
/// `.gitignore`, and the test, bundler, CSS and Playwright config files of
/// the built-in collectors. The list is wider than the collector globs on
/// purpose: a preset or a setup file that a config reads has no fixed name.
pub fn is_config_input(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    let (stem, extension) = lower.rsplit_once('.').unwrap_or((lower.as_str(), ""));
    if matches!(
        extension,
        "json" | "jsonc" | "toml" | "yaml" | "yml" | "lock" | "lockb" | "bzl" | "bazel"
    ) {
        return true;
    }
    if lower.starts_with("tsconfig") || lower.starts_with("jsconfig") {
        return true;
    }
    if matches!(
        lower.as_str(),
        "build" | "workspace" | ".gitignore" | ".gitattributes" | ".bazelrc" | ".bazelversion"
    ) || lower.starts_with("module.bazel")
        || lower.starts_with(".env")
    {
        return true;
    }
    CONFIG_STEM_PREFIXES
        .iter()
        .any(|prefix| stem.starts_with(prefix))
        || CONFIG_STEM_PARTS.iter().any(|part| stem.contains(part))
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
    /// A dirty path is a config input.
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
/// The path must be in `file_set`, be a regular file on disk, have a
/// JavaScript or TypeScript extension, and not be a config input.
pub fn overlay_edit_blocker(
    root: &Path,
    file_set: &FxHashSet<String>,
    path: &str,
) -> Option<OverlayFallback> {
    if is_config_input(path) {
        return Some(OverlayFallback::ConfigInput);
    }
    let is_regular_file = std::fs::symlink_metadata(root.join(path))
        .map(|metadata| metadata.file_type().is_file())
        .unwrap_or(false);
    (!file_set.contains(path) || !has_source_extension(path) || !is_regular_file)
        .then_some(OverlayFallback::NotSourceEdit)
}

/// Returns `true` when the edit of the tracked file `path` can use the overlay.
pub fn is_overlay_edit(root: &Path, file_set: &FxHashSet<String>, path: &str) -> bool {
    overlay_edit_blocker(root, file_set, path).is_none()
}
