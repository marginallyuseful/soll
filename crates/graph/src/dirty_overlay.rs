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

/// Returns `true` when the edit of the tracked file `path` can use the overlay.
///
/// The path must be in `file_set`, be a regular file on disk, have a
/// JavaScript or TypeScript extension, and not be a config input.
pub fn is_overlay_edit(root: &Path, file_set: &FxHashSet<String>, path: &str) -> bool {
    if !file_set.contains(path) || !has_source_extension(path) || is_config_input(path) {
        return false;
    }
    std::fs::symlink_metadata(root.join(path))
        .map(|metadata| metadata.file_type().is_file())
        .unwrap_or(false)
}
