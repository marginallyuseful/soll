//! Core data types for source discovery.
//!
//! These types describe what the discovery layer produces ([`SourceSnapshot`]),
//! how it should behave ([`DiscoveryMode`]), and what knobs the caller can
//! turn ([`DiscoveryOptions`]).

use std::path::PathBuf;

use filescope_git_index::GitIndex;

/// The result of source discovery: which files exist and which changed.
///
/// Produced by a discoverer implementation and consumed by the downstream
/// parser and graph-building pipeline. The snapshot captures a point-in-time
/// view of the project's source files.
#[derive(Debug, Clone)]
pub struct SourceSnapshot {
    /// All source files in the project (absolute paths).
    pub all_files: Vec<PathBuf>,
    /// Root-relative paths for all source files (forward-slash separated).
    ///
    /// Computed once at discovery time from the git index entries. Indices
    /// correspond 1:1 with `all_files`. Downstream consumers should use these
    /// instead of re-deriving root-relative paths from `all_files` via
    /// `normalize_path` + `RootRelativePath::from_absolute`, which is O(path_depth)
    /// per file and adds up significantly at scale.
    pub all_files_relative: Vec<String>,
    /// Files that changed relative to a base ref, if determinable.
    /// `None` means "change detection was not requested or not available".
    pub changed_files: Option<Vec<PathBuf>>,
    /// Wall-clock time in milliseconds for enumerating source files.
    pub listing_ms: u64,
    /// Wall-clock time in milliseconds for computing changed files (tree diff).
    /// Zero when change detection was not requested.
    pub diff_ms: u64,
    /// Parsed git index, when available.
    ///
    /// Populated by [`crate::git::GitSourceDiscovery`] so that downstream
    /// layers (CLI graph builder) can construct a [`filescope_git_index::CacheValidator`]
    /// without re-reading `.git/index`.  `None` for explicit-source discovery
    /// or when the index could not be parsed.
    pub git_index: Option<GitIndex>,
}

/// How the git-based discoverer should collect files.
///
/// Controls the trade-off between completeness and noise: CI builds only
/// need tracked files, while local development should also see modified and
/// untracked files so the developer gets immediate feedback.
#[derive(Debug, Clone, Default)]
pub enum DiscoveryMode {
    /// Auto-detect: CI uses GitTracked; local uses GitAll.
    ///
    /// Heuristic: if `CI=true` or `GITHUB_ACTIONS=true` is set in the
    /// environment, behaves like [`DiscoveryMode::GitTracked`]; otherwise
    /// behaves like [`DiscoveryMode::GitAll`].
    #[default]
    Auto,
    /// Only files known to git (index entries).
    ///
    /// Best for CI where the working tree is clean and only committed
    /// files matter.
    GitTracked,
    /// Git tracked + modified + untracked (local development).
    ///
    /// Includes files the developer has created or changed but not yet
    /// committed, ensuring they appear in affected-set results.
    GitAll,
}

/// Options controlling source discovery behavior.
///
/// Construct via `Default::default()` for sensible defaults, then override
/// individual fields as needed. All fields are public for direct construction.
#[derive(Debug, Clone, Default)]
pub struct DiscoveryOptions {
    /// How to discover files. Defaults to [`DiscoveryMode::Auto`].
    pub mode: DiscoveryMode,
    /// Base ref for change detection (e.g., `"main"`, `"HEAD~1"`).
    /// When `None`, `changed_files` in the snapshot will be `None`.
    pub base_ref: Option<String>,
    /// File extensions to include (without dot). `None` = no filtering.
    ///
    /// Example: `Some(vec!["ts".into(), "tsx".into()])` to only discover
    /// TypeScript files.
    pub extensions: Option<Vec<String>>,
    /// Path prefixes to exclude (relative to root).
    ///
    /// Example: `vec!["node_modules".into(), "dist".into()]` to skip
    /// generated and vendored directories.
    pub exclude: Vec<String>,
    /// When `true`, forces untracked file discovery even if `base_ref` is set.
    /// Default: `false`. Backing field for the CLI `--include-untracked` flag.
    pub include_untracked: bool,
}
