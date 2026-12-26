//! Git-based source discovery using our custom git-index and git-odb crates.
//!
//! [`GitSourceDiscovery`] reads the git index via `soll-git-index` for
//! tracked files and uses the `ignore` crate's parallel walker for untracked
//! file detection. This is the default discoverer used when no explicit file
//! list is provided.
//!
//! # Caching
//!
//! The struct keeps a parsed [`soll_git_index::GitIndex`] between calls.
//! The index is re-parsed only when the mtime or file size of `.git/index`
//! changes, following the same stat-based invalidation strategy that git itself
//! uses. This avoids redundant disk I/O on repeated invocations within the
//! same process (e.g., the language-server or watch mode).
//!
//! # Modes
//!
//! - [`DiscoveryMode::GitTracked`] — only files in the git index
//!   (equivalent to `git ls-files`)
//! - [`DiscoveryMode::GitAll`] — tracked files from the index plus
//!   untracked non-ignored files from the working tree, deduplicated
//! - [`DiscoveryMode::Auto`] — delegates to `GitTracked` in CI,
//!   `GitAll` locally (based on [`crate::ci::is_ci`])

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use soll_git_index::GitIndex;
use soll_git_odb::GitOdb;

use crate::error::DiscoveryError;
use crate::filter::{apply_filters, apply_filters_paths_only};
use crate::traits::SourceDiscovery;
use crate::types::{DiscoveryMode, DiscoveryOptions, SourceSnapshot};

/// Stat-based identity of the `.git/index` file for cache invalidation.
///
/// Uses both mtime and file size, matching the strategy git itself uses for
/// stat cache validity. Mtime alone is insufficient because file copies can
/// preserve timestamps; size alone misses same-size rewrites. Together they
/// provide a cheap, reliable staleness check without hashing.
#[derive(Debug, Clone, PartialEq, Eq)]
struct IndexStat {
    /// Last-modified timestamp of `.git/index`.
    mtime: SystemTime,
    /// File size in bytes of `.git/index`.
    size: u64,
}

/// A parsed git index together with the stat used to detect staleness.
///
/// Stored inside [`GitSourceDiscovery`] so that repeated `discover` calls can
/// skip re-parsing the index when the underlying `.git/index` file has not
/// changed on disk.
struct CachedIndex {
    /// The parsed git index snapshot, ready to iterate entries.
    index: GitIndex,
    /// The stat identity of `.git/index` when this cache was filled.
    stat: IndexStat,
}

/// Git-based source discovery using our custom git-index and git-odb crates.
///
/// Keeps a [`CachedIndex`] that is invalidated by mtime+size when `.git/index`
/// changes. This avoids the cost of re-parsing the index on every `discover`
/// call, which matters in long-lived processes such as a language server or
/// watch-mode daemon.
///
/// Construct via [`GitSourceDiscovery::new`] (lazy) or [`GitSourceDiscovery::open`]
/// (eager), then call [`SourceDiscovery::discover`] with the desired options.
pub struct GitSourceDiscovery {
    /// Parsed git index with its stat for invalidation.
    cached_index: Option<CachedIndex>,
}

impl GitSourceDiscovery {
    /// Create a new git-based discoverer with lazy initialisation.
    ///
    /// The index is parsed on the first [`SourceDiscovery::discover`] call.
    /// Prefer [`Self::open`] when you already know the root and want to catch
    /// repository errors early.
    pub fn new() -> Self {
        Self { cached_index: None }
    }

    /// Open the repository at `root` eagerly and return a ready discoverer.
    ///
    /// Use this when you want to validate that `root` is inside a git repository
    /// before the first `discover` call. Returns [`DiscoveryError::Git`] if the
    /// `.git` directory cannot be found.
    pub fn open(root: &Path) -> Result<Self, DiscoveryError> {
        let git_dir = resolve_git_dir(root)
            .ok_or_else(|| DiscoveryError::Git("not a git repository (no .git found)".into()))?;
        if !git_dir.exists() {
            return Err(DiscoveryError::Git("git directory does not exist".into()));
        }
        Ok(Self { cached_index: None })
    }

    /// Return a reference to the cached index, re-parsing it only if stale.
    ///
    /// Staleness is determined by comparing both the `modified` timestamp and
    /// file size of `.git/index` against the values stored in [`CachedIndex::stat`].
    /// This mirrors git's own stat cache invalidation strategy.
    fn ensure_index(&mut self, root: &Path) -> Result<&GitIndex, DiscoveryError> {
        let git_dir = resolve_git_dir(root)
            .ok_or_else(|| DiscoveryError::Git("not a git repository (no .git found)".into()))?;
        let index_path = git_dir.join("index");
        let current_stat = index_stat_from_path(&index_path);
        let needs_refresh = match (&self.cached_index, &current_stat) {
            (Some(cached), Some(stat)) => cached.stat != *stat,
            _ => true,
        };

        if needs_refresh {
            // Handle missing index (e.g. freshly initialised repo with no commits).
            let index = match std::fs::read(&index_path) {
                Ok(data) => {
                    parse_index_with_mtime(&data, current_stat.as_ref().map(|stat| stat.mtime))?
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    GitIndex::from_entries(Vec::new())
                }
                Err(e) => return Err(DiscoveryError::Io(e)),
            };
            self.cached_index = Some(CachedIndex {
                index,
                stat: current_stat.unwrap_or(IndexStat {
                    mtime: SystemTime::UNIX_EPOCH,
                    size: 0,
                }),
            });
        }

        Ok(&self
            .cached_index
            .as_ref()
            .expect("index was just set")
            .index)
    }
}

impl Default for GitSourceDiscovery {
    /// Returns a lazily-initialised discoverer equivalent to [`Self::new`].
    fn default() -> Self {
        Self::new()
    }
}

impl SourceDiscovery for GitSourceDiscovery {
    fn discover(
        &mut self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        match options.mode {
            DiscoveryMode::GitTracked => self.discover_tracked(root, options),
            DiscoveryMode::GitAll => self.discover_all(root, options),
            DiscoveryMode::Auto => {
                if crate::ci::is_ci() {
                    self.discover_tracked(root, options)
                } else {
                    self.discover_all(root, options)
                }
            }
        }
    }
}

impl GitSourceDiscovery {
    /// Discover all files tracked in the git index.
    ///
    /// Reads the cached index, collects entry paths as absolute paths and their
    /// root-relative strings (already available from the index), then applies
    /// extension and exclude filters from `options`. The `all_files` and
    /// `all_files_relative` lists remain 1:1 index-aligned after filtering.
    fn discover_tracked(
        &mut self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        let listing_start = Instant::now();
        let (files, relatives, git_index) = self.collect_tracked_files(root)?;
        let (all_files, all_files_relative) = apply_filters(files, relatives, root, options);
        let listing_ms = listing_start.elapsed().as_millis() as u64;

        let diff_start = Instant::now();
        let changed_files = self.maybe_compute_changed(root, options, false)?;
        let diff_ms = diff_start.elapsed().as_millis() as u64;

        Ok(SourceSnapshot {
            all_files,
            all_files_relative,
            changed_files,
            listing_ms,
            diff_ms,
            git_index: Some(git_index),
        })
    }

    /// Discover all files visible to the developer: tracked + untracked non-ignored.
    ///
    /// Runs tracked-file collection (index read) and untracked-file collection
    /// (ignore crate parallel walker) in parallel via [`rayon::join`], so total
    /// wall-clock time is `max(tracked, untracked)` instead of `tracked + untracked`.
    /// The two result sets are deduplicated using a borrowed `HashSet<&Path>`.
    ///
    /// Tracked files obtain their relative paths directly from the git index
    /// entries (already forward-slash separated). Untracked files derive their
    /// relative paths via `strip_prefix(root)` with OS separator conversion.
    /// The `all_files` and `all_files_relative` lists remain 1:1 index-aligned
    /// after deduplication and filtering.
    fn discover_all(
        &mut self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        let listing_start = Instant::now();

        // We need to read the index once for the tracked path and also pass
        // a copy of the git_index to the snapshot. Since GitIndex is Clone,
        // we parse it here and share.
        let git_dir = resolve_git_dir(root)
            .ok_or_else(|| DiscoveryError::Git("not a git repository (no .git found)".into()))?;
        let index_path = git_dir.join("index");
        let index_mtime = index_stat_from_path(&index_path).map(|stat| stat.mtime);
        let git_index = match std::fs::read(&index_path) {
            Ok(data) => parse_index_with_mtime(&data, index_mtime)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                GitIndex::from_entries(Vec::new())
            }
            Err(e) => return Err(DiscoveryError::Io(e)),
        };

        // Collect tracked files from the parsed index.
        // The index entries are already forward-slash separated root-relative strings.
        let (tracked, tracked_relatives): (Vec<PathBuf>, Vec<String>) = git_index
            .entries()
            .iter()
            .map(|entry| {
                let path_str = String::from_utf8_lossy(entry.path.as_ref());
                let relative = path_str.into_owned();
                let absolute = root.join(&relative);
                (absolute, relative)
            })
            .unzip();

        // Collect untracked files. When core.fsmonitor is configured to use
        // Watchman, query it via IPC — this is much faster than a directory
        // walk (~300ms vs ~800ms on 93K-file repos). Gating on core.fsmonitor
        // ensures the repo has been set up with proper .watchmanconfig ignore
        // rules, so the Watchman file list is reasonably close to what
        // gitignore would produce. Fall back to the ignore-crate parallel
        // walker when Watchman is not configured or the query fails.
        let mut novel_untracked: Vec<(PathBuf, String)> = {
            let tracked_set: HashSet<&str> = tracked_relatives.iter().map(|s| s.as_str()).collect();

            let watchman_result = if has_watchman_fsmonitor(&git_dir) {
                try_watchman_untracked(root, &tracked_set)
            } else {
                None
            };

            if let Some(untracked) = watchman_result {
                untracked
            } else {
                let root_owned = root.to_path_buf();
                let untracked = collect_untracked_files(&root_owned)?;
                let seen: HashSet<&Path> = tracked.iter().map(|p| p.as_path()).collect();
                untracked
                    .into_iter()
                    .filter(|p| !seen.contains(p.as_path()))
                    .filter_map(|p| {
                        let rel = p.strip_prefix(root).ok()?;
                        let rel_str = rel
                            .components()
                            .map(|c| c.as_os_str().to_string_lossy())
                            .collect::<Vec<_>>()
                            .join("/");
                        Some((p, rel_str))
                    })
                    .collect()
            }
        };
        novel_untracked.sort_unstable_by(|left, right| left.1.cmp(&right.1));

        let mut files = tracked;
        let mut relatives = tracked_relatives;
        files.reserve(novel_untracked.len());
        relatives.reserve(novel_untracked.len());
        for (abs, rel) in novel_untracked {
            files.push(abs);
            relatives.push(rel);
        }

        let (all_files, all_files_relative) = apply_filters(files, relatives, root, options);
        let listing_ms = listing_start.elapsed().as_millis() as u64;

        let diff_start = Instant::now();
        let changed_files = self.maybe_compute_changed(root, options, true)?;
        let diff_ms = diff_start.elapsed().as_millis() as u64;

        Ok(SourceSnapshot {
            all_files,
            all_files_relative,
            changed_files,
            listing_ms,
            diff_ms,
            git_index: Some(git_index),
        })
    }

    /// Compute changed files if `options.base_ref` is provided, otherwise return `None`.
    fn maybe_compute_changed(
        &mut self,
        root: &Path,
        options: &DiscoveryOptions,
        include_untracked: bool,
    ) -> Result<Option<Vec<PathBuf>>, DiscoveryError> {
        match &options.base_ref {
            Some(base_ref) => {
                let base_ref = base_ref.clone();
                let mut changed = self.compute_changed(root, &base_ref, options)?;
                if !crate::ci::is_ci() {
                    add_working_tree_changes(&mut changed, root, options, include_untracked)?;
                }
                Ok(Some(changed))
            }
            None => Ok(None),
        }
    }

    /// Compute files changed between a base ref and HEAD using in-process git-odb tree diff.
    ///
    /// Resolves both refs to their commit OIDs and uses [`GitOdb::diff_tree_paths`]
    /// to walk changes by OID comparison only — no blob diffing, no rename tracking.
    ///
    /// Returns absolute paths filtered by the same extension/exclude rules as the
    /// main file list. Returns [`DiscoveryError::InvalidBaseRef`] if the ref cannot
    /// be resolved.
    fn compute_changed(
        &mut self,
        root: &Path,
        base_ref: &str,
        options: &DiscoveryOptions,
    ) -> Result<Vec<PathBuf>, DiscoveryError> {
        let odb = GitOdb::open(root).ok_or_else(|| DiscoveryError::InvalidBaseRef {
            ref_name: base_ref.to_string(),
            reason: "cannot open git object database".to_string(),
        })?;

        // Resolve base ref.
        let base_oid = odb
            .resolve_rev(base_ref)
            .map_err(|err| DiscoveryError::InvalidBaseRef {
                ref_name: base_ref.to_string(),
                reason: err.reason,
            })?;

        // Resolve HEAD.
        let head_oid = odb
            .resolve_ref("HEAD")
            .ok_or_else(|| DiscoveryError::Git("cannot resolve HEAD".into()))?;

        // Diff the two trees.
        let changed_paths = odb
            .diff_tree_paths(&base_oid, &head_oid)
            .ok_or_else(|| DiscoveryError::Git("tree diff failed".into()))?;

        let files: Vec<PathBuf> = changed_paths.iter().map(|rel| root.join(rel)).collect();

        Ok(apply_filters_paths_only(files, root, options))
    }

    /// Collect tracked files from the cached git index.
    ///
    /// Uses [`Self::ensure_index`] to obtain a potentially-cached index,
    /// then iterates its entries to produce a list of absolute paths and their
    /// root-relative strings. The index entries are already forward-slash
    /// separated root-relative strings, so no path manipulation is needed.
    /// Also returns a clone of the parsed `GitIndex` for the snapshot.
    ///
    /// The returned `(files, relatives, git_index)` triple has `files[i]` and
    /// `relatives[i]` referring to the same entry.
    fn collect_tracked_files(
        &mut self,
        root: &Path,
    ) -> Result<(Vec<PathBuf>, Vec<String>, GitIndex), DiscoveryError> {
        let index = self.ensure_index(root)?;

        let mut files: Vec<PathBuf> = Vec::with_capacity(index.len());
        let mut relatives: Vec<String> = Vec::with_capacity(index.len());
        for entry in index.entries() {
            let path_str = String::from_utf8_lossy(entry.path.as_ref());
            let relative = path_str.into_owned();
            files.push(root.join(&relative));
            relatives.push(relative);
        }

        let git_index = index.clone();
        Ok((files, relatives, git_index))
    }

    /// Finds the git repository root from any directory within a repo.
    ///
    /// Walks up the directory tree looking for a `.git` directory or file.
    /// Returns the canonicalized working directory path.
    /// Returns [`DiscoveryError::Git`] if the directory is not inside a
    /// git repository.
    pub fn find_git_root(dir: &Path) -> Result<PathBuf, DiscoveryError> {
        let mut current = dir.to_path_buf();
        loop {
            let dot_git = current.join(".git");
            if dot_git.exists() {
                return std::fs::canonicalize(&current).map_err(DiscoveryError::Io);
            }
            if !current.pop() {
                return Err(DiscoveryError::Git(
                    "not a git repository (no .git found)".into(),
                ));
            }
        }
    }

    /// Detects the default branch of the repository (`main` or `master`).
    ///
    /// Checks local branch refs — returns `"main"` if it exists, otherwise
    /// falls back to `"master"`.
    pub fn detect_default_branch(root: &Path) -> Result<String, DiscoveryError> {
        let git_dir = resolve_git_dir(root)
            .ok_or_else(|| DiscoveryError::Git("not a git repository".into()))?;

        // Check loose ref first.
        if git_dir.join("refs/heads/main").exists() {
            return Ok("main".to_string());
        }

        // Check packed-refs.
        if let Ok(packed) = std::fs::read_to_string(git_dir.join("packed-refs")) {
            for line in packed.lines() {
                if line.starts_with('#') {
                    continue;
                }
                if let Some((_oid, name)) = line.split_once(' ') {
                    if name == "refs/heads/main" {
                        return Ok("main".to_string());
                    }
                }
            }
        }

        Ok("master".to_string())
    }

    /// Computes the merge-base (common ancestor) between HEAD and a branch.
    ///
    /// Uses [`GitOdb::merge_base`] for in-process computation, falling back
    /// to `git merge-base` subprocess if the in-process approach fails.
    pub fn compute_merge_base(root: &Path, branch: &str) -> Result<String, DiscoveryError> {
        // Try in-process merge-base first.
        if let Some(odb) = GitOdb::open(root) {
            if let Some(head_oid) = odb.resolve_ref("HEAD") {
                if let Ok(branch_oid) = odb.resolve_rev(branch) {
                    if let Some(base_oid) = odb.merge_base(&head_oid, &branch_oid) {
                        return Ok(soll_git_odb::bytes_to_hex(&base_oid));
                    }
                }
            }
        }

        // Fallback: subprocess (handles edge cases like shallow clones).
        let output = Command::new("git")
            .args(["merge-base", "HEAD", branch])
            .current_dir(root)
            .output()?;
        if !output.status.success() {
            return Err(DiscoveryError::InvalidBaseRef {
                ref_name: branch.to_string(),
                reason: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// Reads a file's content at an arbitrary git revision, in-process via
    /// [`GitOdb`] (no `git` subprocess on the common path — this is called
    /// from the napi bindings' `getAffectedFiles` hot path, so a subprocess
    /// per manifest diff would be a real perf regression there).
    ///
    /// `rev` accepts "HEAD", a full 40-char hex SHA, a branch/tag name, or
    /// any of those with a trailing `~N` (first-parent ancestor walk).
    /// `rel_path` is relative to `root` using forward slashes. Returns
    /// `None` if `root` is not a git repo, `rev` cannot be resolved, or
    /// the path has no blob at that revision.
    pub fn read_file_at_rev(root: &Path, rev: &str, rel_path: &str) -> Option<String> {
        let odb = GitOdb::open(root)?;
        let commit_oid = odb.resolve_rev(rev).ok()?;
        let tree = odb.collect_tree_oids(&commit_oid)?;
        let blob_oid = tree.get(rel_path)?;
        let obj = odb.read_object(blob_oid)?;
        String::from_utf8(obj.data).ok()
    }

    /// Collects uncommitted changes (staged + unstaged) relative to HEAD.
    ///
    /// Runs `git diff --name-only HEAD` subprocess and returns absolute paths.
    /// This is only used on the `--base` cold path, not the hot path.
    fn collect_uncommitted_changes(root: &Path) -> Result<Vec<PathBuf>, DiscoveryError> {
        let output = Command::new("git")
            .args(["diff", "--name-only", "HEAD"])
            .current_dir(root)
            .output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(DiscoveryError::Git(
                format!("git diff failed: {stderr}").into(),
            ));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| root.join(line))
            .collect())
    }

    pub fn prefetch_working_tree(root: &Path) {
        if crate::ci::is_ci() {
            return;
        }
        let owned = root.to_path_buf();
        let worker_root = owned.clone();
        let handle = std::thread::spawn(move || run_working_tree_status(&worker_root));
        if let Ok(mut slot) = PREFETCHED_STATUS.lock() {
            *slot = Some((owned, handle));
        }
    }

    pub fn uncommitted_changes(root: &Path) -> Result<Vec<PathBuf>, DiscoveryError> {
        let mut status = working_tree_status(root, None)?;
        if let Some(failure) = status.failures.first() {
            return Err(DiscoveryError::Git(failure.clone().into()));
        }
        status.changed.append(&mut status.untracked);
        Ok(status.changed)
    }

    pub fn working_tree_notices(root: &Path, working_tree_used: bool) -> Vec<String> {
        let mut notices = Vec::new();
        if crate::ci::is_ci() || !working_tree_used {
            return notices;
        }
        let has_commit = GitOdb::open(root).is_some_and(|odb| odb.resolve_ref("HEAD").is_some())
            || git_resolves_head(root);
        if !has_commit {
            notices.push(
                "soll: repository has no commit; the changed set holds the staged and untracked files, and HEAD cannot serve as a base"
                    .to_string(),
            );
        }
        notices.extend(
            working_tree_warnings()
                .into_iter()
                .map(|warning| format!("soll: warning: {}", warning.message)),
        );
        let left_out = LEFT_OUT_UNTRACKED.swap(0, Ordering::Relaxed);
        if left_out > 0 {
            notices.push(format!(
                "soll: untracked files left out of the changed set: {left_out}; pass --include-untracked to add them"
            ));
        }
        notices
    }

    /// Computes all changed files: committed since merge-base + uncommitted + untracked.
    ///
    /// Auto-detects the default branch if `base_branch` is `None`. Combines:
    /// 1. Committed changes between merge-base and HEAD (git-odb tree diff)
    /// 2. Uncommitted changes (staged + unstaged vs HEAD)
    /// 3. Untracked non-ignored files
    ///
    /// Returns deduplicated absolute paths.
    pub fn compute_all_changes(
        root: &Path,
        base_branch: Option<&str>,
    ) -> Result<Vec<PathBuf>, DiscoveryError> {
        let branch = match base_branch {
            Some(b) => b.to_string(),
            None => Self::detect_default_branch(root)?,
        };

        let mut seen = HashSet::new();
        let mut files = Vec::new();

        // 1. Committed changes since merge-base (may fail on initial commit)
        if let Ok(merge_base) = Self::compute_merge_base(root, &branch) {
            let mut discoverer = Self::new();
            let options = DiscoveryOptions {
                base_ref: Some(merge_base.clone()),
                ..Default::default()
            };
            if let Ok(committed) = discoverer.compute_changed(root, &merge_base, &options) {
                for path in committed {
                    if seen.insert(path.clone()) {
                        files.push(path);
                    }
                }
            }
        }

        // 2. Uncommitted changes (staged + unstaged)
        if let Ok(uncommitted) = Self::collect_uncommitted_changes(root) {
            for path in uncommitted {
                if seen.insert(path.clone()) {
                    files.push(path);
                }
            }
        }

        // 3. Untracked files
        if let Ok(untracked) = collect_untracked_files(root) {
            for path in untracked {
                if seen.insert(path.clone()) {
                    files.push(path);
                }
            }
        }

        Ok(files)
    }
}

type StatusResult = Result<WorkingTreeStatus, String>;

type PrefetchedStatus = (PathBuf, std::thread::JoinHandle<StatusResult>);

static PREFETCHED_STATUS: Mutex<Option<PrefetchedStatus>> = Mutex::new(None);

static LEFT_OUT_UNTRACKED: AtomicUsize = AtomicUsize::new(0);

static WORKING_TREE_WARNINGS: Mutex<Vec<WorkingTreeWarning>> = Mutex::new(Vec::new());

/// A condition of the working tree that the run reports and goes on with.
#[derive(Clone, Debug)]
pub struct WorkingTreeWarning {
    pub code: &'static str,
    pub message: String,
}

pub fn working_tree_warnings() -> Vec<WorkingTreeWarning> {
    WORKING_TREE_WARNINGS
        .lock()
        .map(|list| list.clone())
        .unwrap_or_default()
}

fn record_warning(code: &'static str, message: String) {
    if let Ok(mut list) = WORKING_TREE_WARNINGS.lock() {
        if !list.iter().any(|known| known.message == message) {
            list.push(WorkingTreeWarning { code, message });
        }
    }
}

struct DeletedPath {
    dir: PathBuf,
    relative: String,
    absolute: PathBuf,
}

#[derive(Default)]
struct WorkingTreeStatus {
    changed: Vec<PathBuf>,
    untracked: Vec<PathBuf>,
    deleted: Vec<DeletedPath>,
    failures: Vec<String>,
}

fn add_working_tree_changes(
    changed: &mut Vec<PathBuf>,
    root: &Path,
    options: &DiscoveryOptions,
    include_untracked: bool,
) -> Result<(), DiscoveryError> {
    let mut status = match working_tree_status(root, options.base_ref.as_deref()) {
        Ok(status) => status,
        Err(error) => {
            record_warning(
                "WORKING_TREE_UNKNOWN",
                format!("{error}; the changed set has the committed changes only"),
            );
            return Ok(());
        }
    };
    for failure in std::mem::take(&mut status.failures) {
        record_warning(
            "WORKING_TREE_UNKNOWN",
            format!("{failure}; the changed set misses the edits of that directory"),
        );
    }
    let mut extra = status.changed;
    if include_untracked {
        extra.extend(status.untracked);
    } else {
        LEFT_OUT_UNTRACKED.store(status.untracked.len(), Ordering::Relaxed);
    }
    let mut seen: HashSet<PathBuf> = changed.iter().cloned().collect();
    for path in apply_filters_paths_only(extra, root, options) {
        if seen.insert(path.clone()) {
            changed.push(path);
        }
    }
    Ok(())
}

fn working_tree_status(
    root: &Path,
    base_ref: Option<&str>,
) -> Result<WorkingTreeStatus, DiscoveryError> {
    let mut status = prefetched_or_fresh_status(root)?;
    resolve_deleted_paths(&mut status, root, base_ref);
    Ok(status)
}

fn prefetched_or_fresh_status(root: &Path) -> Result<WorkingTreeStatus, DiscoveryError> {
    let prefetched = PREFETCHED_STATUS
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if let Some((prefetched_root, handle)) = prefetched {
        if prefetched_root == root {
            if let Ok(result) = handle.join() {
                return result.map_err(|message| DiscoveryError::Git(message.into()));
            }
        }
    }
    run_working_tree_status(root).map_err(|message| DiscoveryError::Git(message.into()))
}

fn git_resolves_head(root: &Path) -> bool {
    Command::new("git")
        .args([
            "--no-optional-locks",
            "rev-parse",
            "--verify",
            "--quiet",
            "HEAD",
        ])
        .current_dir(root)
        .output()
        .is_ok_and(|output| output.status.success())
}

fn run_working_tree_status(root: &Path) -> StatusResult {
    let mut status = WorkingTreeStatus::default();
    collect_status(root, &mut status, false)?;
    Ok(status)
}

fn collect_status(dir: &Path, status: &mut WorkingTreeStatus, nested: bool) -> Result<(), String> {
    let mut command = Command::new("git");
    command
        .args([
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ])
        .current_dir(dir);
    if nested {
        command
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE");
    }
    let output = command
        .output()
        .map_err(|error| format!("cannot run git status in {}: {error}", dir.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr.lines().next().unwrap_or("no message");
        return Err(format!(
            "git status failed in {} ({}): {reason}; the working tree is unknown, so soll does not select tests without it",
            dir.display(),
            output.status
        ));
    }
    for entry in output.stdout.split(|byte| *byte == 0) {
        let Some((code, path)) = entry.split_at_checked(3) else {
            continue;
        };
        if path.is_empty() || path.ends_with(b"/") {
            continue;
        }
        if path.split(|byte| *byte == b'/').any(|part| part == b".git") {
            continue;
        }
        let Ok(path_text) = std::str::from_utf8(path) else {
            record_warning(
                "PATH_NOT_UTF8",
                format!(
                    "the path {} in {} has no UTF-8 name; the changed set leaves it out",
                    String::from_utf8_lossy(path),
                    dir.display()
                ),
            );
            continue;
        };
        let absolute = dir.join(path_text);
        let deleted = code[0] == b'D' || code[1] == b'D';
        match code[0] {
            b'?' => status.untracked.push(absolute),
            b'!' => {}
            _ if deleted && std::fs::symlink_metadata(&absolute).is_err() => {
                status.deleted.push(DeletedPath {
                    dir: dir.to_path_buf(),
                    relative: path_text.to_string(),
                    absolute,
                });
            }
            _ if absolute.is_dir() && absolute.join(".git").exists() => {
                if let Err(failure) = collect_status(&absolute, status, true) {
                    status.failures.push(failure);
                }
            }
            _ => status.changed.push(absolute),
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Presence {
    File,
    Submodule,
}

fn presence_in_revision(
    dir: &Path,
    nested: bool,
    revision: &str,
    relatives: &[&str],
    found: &mut HashMap<String, Presence>,
) -> Option<()> {
    for chunk in relatives.chunks(200) {
        let mut command = Command::new("git");
        command
            .args(["--no-optional-locks", "ls-tree", "-z", revision, "--"])
            .env("GIT_LITERAL_PATHSPECS", "1")
            .current_dir(dir);
        for relative in chunk {
            command.arg(relative);
        }
        if nested {
            command.env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
        }
        let output = command.output().ok()?;
        if !output.status.success() {
            continue;
        }
        for entry in output.stdout.split(|byte| *byte == 0) {
            let Some(tab) = entry.iter().position(|byte| *byte == b'\t') else {
                continue;
            };
            let kind = if entry.starts_with(b"160000") {
                Presence::Submodule
            } else {
                Presence::File
            };
            let name = String::from_utf8_lossy(&entry[tab + 1..]).into_owned();
            let slot = found.entry(name).or_insert(kind);
            if kind == Presence::File {
                *slot = kind;
            }
        }
    }
    Some(())
}

fn resolve_deleted_paths(status: &mut WorkingTreeStatus, root: &Path, base_ref: Option<&str>) {
    let deleted = std::mem::take(&mut status.deleted);
    let mut dirs: Vec<&Path> = deleted.iter().map(|path| path.dir.as_path()).collect();
    dirs.sort();
    dirs.dedup();
    for dir in dirs {
        let group: Vec<&DeletedPath> = deleted.iter().filter(|path| path.dir == dir).collect();
        let relatives: Vec<&str> = group.iter().map(|path| path.relative.as_str()).collect();
        let mut revisions = vec!["HEAD"];
        if let (Some(base), true) = (base_ref, dir == root) {
            revisions.push(base);
        }
        let mut found = HashMap::new();
        let known = revisions.iter().all(|revision| {
            presence_in_revision(dir, dir != root, revision, &relatives, &mut found).is_some()
        });
        for path in group {
            match (known, found.get(&path.relative)) {
                (true, None) => {}
                (true, Some(Presence::Submodule)) => record_warning(
                    "SUBMODULE_REMOVED",
                    format!(
                        "submodule {} is removed; the changed set has no file of it",
                        path.relative
                    ),
                ),
                _ => status.changed.push(path.absolute.clone()),
            }
        }
    }
}

/// Checks whether the git config has `core.fsmonitor` set to a Watchman hook.
///
/// Reads `.git/config` directly (no subprocess) and looks for `fsmonitor`
/// in the `[core]` section. Returns `true` when the value contains "watchman"
/// (e.g. `rs-git-fsmonitor`, `/path/to/watchman-hook`, or any custom script
/// with "watchman" in its path).
fn has_watchman_fsmonitor(git_dir: &Path) -> bool {
    let config_path = git_dir.join("config");
    let content = match std::fs::read_to_string(&config_path) {
        Ok(c) => c,
        Err(_) => return false,
    };

    // Simple INI parse: find [core] section, then look for fsmonitor key.
    let mut in_core = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_core = trimmed.eq_ignore_ascii_case("[core]");
            continue;
        }
        if in_core {
            if let Some(value) = trimmed
                .strip_prefix("fsmonitor")
                .and_then(|rest| rest.trim_start().strip_prefix('='))
            {
                let val = value.trim();
                return val.contains("watchman");
            }
        }
    }
    false
}

/// Attempts to find untracked files via Watchman IPC.
///
/// Queries Watchman for all files under `root`, then subtracts the git-tracked
/// set to find only truly untracked files. Returns `None` if Watchman is not
/// available or the query fails, so the caller can fall back to the directory walk.
fn try_watchman_untracked(
    root: &Path,
    tracked_set: &HashSet<&str>,
) -> Option<Vec<(PathBuf, String)>> {
    let mut wm =
        soll_watchman::client::WatchmanClient::connect_auto(std::time::Duration::from_millis(50))?;
    let all_files = wm.query_all_files(root).ok()?;

    let novel: Vec<(PathBuf, String)> = all_files
        .into_iter()
        .filter(|rel| !tracked_set.contains(rel.as_str()))
        .map(|rel| {
            let abs = root.join(&rel);
            (abs, rel)
        })
        .collect();

    Some(novel)
}

/// Collect untracked, non-ignored files from the working tree using the `ignore` crate.
///
/// Uses `ignore::WalkBuilder` with parallel walking to enumerate files that
/// are present on disk but not tracked by git, respecting `.gitignore` rules.
fn collect_untracked_files(root: &Path) -> Result<Vec<PathBuf>, DiscoveryError> {
    // Read the git index to know which files are tracked.
    let git_dir = resolve_git_dir(root)
        .ok_or_else(|| DiscoveryError::Git("not a git repository (no .git found)".into()))?;
    let index_path = git_dir.join("index");
    let tracked_set: HashSet<PathBuf> = if let Ok(data) = std::fs::read(&index_path) {
        if let Some(index) = GitIndex::parse(&data) {
            index
                .entries()
                .iter()
                .map(|entry| {
                    let path_str = String::from_utf8_lossy(entry.path.as_ref());
                    root.join(path_str.as_ref())
                })
                .collect()
        } else {
            HashSet::new()
        }
    } else {
        HashSet::new()
    };

    // Walk the working tree with gitignore support.
    // `hidden(false)` includes dot-files (like `.eslintrc`) which git also
    // considers as untracked. The `.git/` directory is explicitly filtered
    // out in the callback because the `ignore` crate's gitignore handling
    // may not exclude it in all configurations.
    let dot_git = root.join(".git");
    let results: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let tracked_set = Arc::new(tracked_set);
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_global(true)
        .git_ignore(true)
        .git_exclude(true)
        .build_parallel();

    walker.run(|| {
        let dot_git = dot_git.clone();
        let tracked_set = Arc::clone(&tracked_set);
        let results = Arc::clone(&results);
        Box::new(move |entry| {
            if let Ok(entry) = entry {
                let path = entry.path();
                // Skip .git directory and its contents.
                if path.starts_with(&dot_git) {
                    return ignore::WalkState::Continue;
                }
                if entry.file_type().is_some_and(|ft| ft.is_file()) {
                    let path = entry.into_path();
                    if !tracked_set.contains(&path) {
                        if let Ok(mut files) = results.lock() {
                            files.push(path);
                        }
                    }
                }
            }
            ignore::WalkState::Continue
        })
    });

    let files = Arc::try_unwrap(results)
        .expect("all walker threads finished")
        .into_inner()
        .expect("mutex should not be poisoned");
    Ok(files)
}

/// Resolve the `.git` directory, handling worktrees where `.git` is a file.
///
/// If `.git` is a directory, returns it directly. If `.git` is a file
/// containing `gitdir: <path>`, resolves to the actual git directory.
/// Returns `None` if `.git` does not exist.
pub(crate) fn resolve_git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        Some(dot_git)
    } else if dot_git.is_file() {
        let content = std::fs::read_to_string(&dot_git).ok()?;
        let gitdir = content.strip_prefix("gitdir: ")?.trim();
        let path = Path::new(gitdir);
        if path.is_absolute() {
            Some(path.to_path_buf())
        } else {
            Some(root.join(path))
        }
    } else {
        None
    }
}

fn parse_index_with_mtime(
    data: &[u8],
    mtime: Option<SystemTime>,
) -> Result<GitIndex, DiscoveryError> {
    let index = GitIndex::parse(data)
        .ok_or_else(|| DiscoveryError::Git("failed to parse .git/index".into()))?;
    Ok(match mtime {
        Some(mtime) => index.with_file_mtime(mtime),
        None => index,
    })
}

/// Read the stat identity (mtime + size) of an index file path.
///
/// Returns `None` if the file does not exist or its metadata cannot be read.
fn index_stat_from_path(path: &Path) -> Option<IndexStat> {
    let meta = std::fs::metadata(path).ok()?;
    Some(IndexStat {
        mtime: meta.modified().ok()?,
        size: meta.len(),
    })
}
