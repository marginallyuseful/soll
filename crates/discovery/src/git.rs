//! Git-based source discovery using the repository index and working tree.
//!
//! [`GitSourceDiscovery`] reads the git index via `gix` (gitoxide) for
//! tracked files and uses the gix dirwalk API for untracked file detection.
//! This is the default discoverer used when no explicit file list is provided.
//!
//! # Caching
//!
//! The struct keeps an open [`gix::Repository`] handle and a parsed
//! [`gix::index::File`] between calls. The index is re-parsed only when the
//! mtime or file size of `.git/index` changes, following the same stat-based
//! invalidation strategy that git itself uses. This avoids redundant disk I/O
//! on repeated invocations within the same process (e.g., the language-server
//! or watch mode).
//!
//! # Modes
//!
//! - [`DiscoveryMode::GitTracked`] — only files in the git index
//!   (equivalent to `git ls-files`)
//! - [`DiscoveryMode::GitAll`] — tracked files from the index plus
//!   untracked non-ignored files from the working tree, deduplicated
//! - [`DiscoveryMode::Auto`] — delegates to `GitTracked` in CI,
//!   `GitAll` locally (based on [`crate::ci::is_ci`])

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime};

use crate::error::DiscoveryError;
use crate::filter::apply_filters;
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
    /// The reference-counted git index snapshot, ready to iterate entries.
    index: gix::worktree::Index,
    /// The stat identity of `.git/index` when this cache was filled.
    stat: IndexStat,
}

/// Git-based source discovery using the repository index and working tree.
///
/// Keeps a cached [`gix::Repository`] handle (opened once, on first use) and
/// a [`CachedIndex`] that is invalidated by mtime+size when `.git/index`
/// changes. This avoids the cost of re-opening the repository and re-parsing
/// the index on every `discover` call, which matters in long-lived processes
/// such as a language server or watch-mode daemon.
///
/// Construct via [`GitSourceDiscovery::new`] (lazy) or [`GitSourceDiscovery::open`]
/// (eager), then call [`SourceDiscovery::discover`] with the desired options.
pub struct GitSourceDiscovery {
    /// The opened repository handle, initialised on first use.
    repo: Option<gix::Repository>,
    /// Parsed git index with its stat for invalidation.
    cached_index: Option<CachedIndex>,
}

impl GitSourceDiscovery {
    /// Create a new git-based discoverer with lazy initialisation.
    ///
    /// The repository is opened and the index is parsed on the first
    /// [`SourceDiscovery::discover`] call. Prefer [`Self::open`] when
    /// you already know the root and want to catch repository errors early.
    pub fn new() -> Self {
        Self {
            repo: None,
            cached_index: None,
        }
    }

    /// Open the repository at `root` eagerly and return a ready discoverer.
    ///
    /// Use this when you want to validate that `root` is inside a git repository
    /// before the first `discover` call. Returns [`DiscoveryError::Git`] if the
    /// repository cannot be opened.
    pub fn open(root: &Path) -> Result<Self, DiscoveryError> {
        let repo = gix::open(root).map_err(|e| DiscoveryError::Git(Box::new(e)))?;
        Ok(Self {
            repo: Some(repo),
            cached_index: None,
        })
    }

    /// Return a reference to the open repository, opening it if necessary.
    ///
    /// After the first successful call `self.repo` is always `Some`, so
    /// subsequent calls are a no-op. This avoids reopening the
    /// repository on every `discover` invocation.
    fn ensure_repo(&mut self, root: &Path) -> Result<&gix::Repository, DiscoveryError> {
        if self.repo.is_none() {
            let repo = gix::open(root).map_err(|e| DiscoveryError::Git(Box::new(e)))?;
            self.repo = Some(repo);
        }
        Ok(self.repo.as_ref().expect("repo was just set"))
    }

    /// Return a reference to the cached index, re-parsing it only if stale.
    ///
    /// Staleness is determined by comparing both the `modified` timestamp and
    /// file size of `.git/index` against the values stored in [`CachedIndex::stat`].
    /// This mirrors git's own stat cache invalidation strategy.
    fn ensure_index(&mut self, root: &Path) -> Result<&gix::worktree::Index, DiscoveryError> {
        let current_stat = index_stat(root);
        let needs_refresh = match (&self.cached_index, &current_stat) {
            (Some(cached), Some(stat)) => cached.stat != *stat,
            _ => true,
        };

        if needs_refresh {
            self.ensure_repo(root)?;
            let index = self
                .repo
                .as_ref()
                .expect("repo was just ensured")
                .index_or_empty()
                .map_err(|e| DiscoveryError::Git(Box::new(e)))?;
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
    /// Reads the cached index, collects entry paths as absolute paths, then
    /// applies extension and exclude filters from `options`.
    fn discover_tracked(
        &mut self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        let listing_start = Instant::now();
        let files = self.collect_tracked_files(root)?;
        let filtered = apply_filters(files, root, options);
        let listing_ms = listing_start.elapsed().as_millis() as u64;

        let diff_start = Instant::now();
        let changed_files = self.maybe_compute_changed(root, options)?;
        let diff_ms = diff_start.elapsed().as_millis() as u64;

        Ok(SourceSnapshot {
            all_files: filtered,
            changed_files,
            listing_ms,
            diff_ms,
        })
    }

    /// Discover all files visible to the developer: tracked + untracked non-ignored.
    ///
    /// Runs tracked-file collection (index read) and untracked-file collection
    /// (gix dirwalk) in parallel via [`rayon::join`], so total wall-clock time is
    /// `max(tracked, untracked)` instead of `tracked + untracked`. The two result
    /// sets are deduplicated using a borrowed `HashSet<&Path>` (zero clones).
    fn discover_all(
        &mut self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<SourceSnapshot, DiscoveryError> {
        let listing_start = Instant::now();

        // Run both collections in parallel. Each closure opens its own repo
        // because gix::Repository is !Sync. The cost of the second open is
        // small compared to the wall-clock savings from overlapping I/O.
        let (tracked_result, untracked_result) = rayon::join(
            || -> Result<Vec<PathBuf>, DiscoveryError> {
                let repo = gix::open(root).map_err(|e| DiscoveryError::Git(Box::new(e)))?;
                let index = repo
                    .index_or_empty()
                    .map_err(|e| DiscoveryError::Git(Box::new(e)))?;
                let mut files = Vec::with_capacity(index.entries().len());
                for entry in index.entries() {
                    let path_bstr = entry.path(&index);
                    files.push(root.join(PathBuf::from(path_bstr.to_string())));
                }
                Ok(files)
            },
            || -> Result<Vec<PathBuf>, DiscoveryError> {
                let repo = gix::open(root).map_err(|e| DiscoveryError::Git(Box::new(e)))?;
                let index = repo
                    .index_or_empty()
                    .map_err(|e| DiscoveryError::Git(Box::new(e)))?;
                let dw_options = repo
                    .dirwalk_options()
                    .map_err(|e| DiscoveryError::Git(Box::new(e)))?
                    .emit_untracked(gix::dir::walk::EmissionMode::Matching);
                let iter = repo
                    .dirwalk_iter(
                        index,
                        std::iter::empty::<gix::bstr::BString>(),
                        Default::default(),
                        dw_options,
                    )
                    .map_err(|e| DiscoveryError::Git(Box::new(e)))?;
                let mut files = Vec::new();
                for item in iter {
                    let item = item.map_err(|e| DiscoveryError::Git(Box::new(e)))?;
                    if item.entry.status == gix::dir::entry::Status::Untracked {
                        let rel = gix::path::from_bstr(item.entry.rela_path);
                        files.push(root.join(rel));
                    }
                }
                Ok(files)
            },
        );

        let tracked = tracked_result?;
        let untracked = untracked_result?;

        // Deduplicate using a borrowed set (zero PathBuf clones).
        let novel_untracked: Vec<PathBuf> = {
            let seen: HashSet<&Path> = tracked.iter().map(|p| p.as_path()).collect();
            untracked
                .into_iter()
                .filter(|p| !seen.contains(p.as_path()))
                .collect()
        };

        let mut files = tracked;
        files.reserve(novel_untracked.len());
        files.extend(novel_untracked);

        let filtered = apply_filters(files, root, options);
        let listing_ms = listing_start.elapsed().as_millis() as u64;

        let diff_start = Instant::now();
        let changed_files = self.maybe_compute_changed(root, options)?;
        let diff_ms = diff_start.elapsed().as_millis() as u64;

        Ok(SourceSnapshot {
            all_files: filtered,
            changed_files,
            listing_ms,
            diff_ms,
        })
    }

    /// Compute changed files if `options.base_ref` is provided, otherwise return `None`.
    fn maybe_compute_changed(
        &mut self,
        root: &Path,
        options: &DiscoveryOptions,
    ) -> Result<Option<Vec<PathBuf>>, DiscoveryError> {
        match &options.base_ref {
            Some(base_ref) => {
                let base_ref = base_ref.clone();
                Ok(Some(self.compute_changed(root, &base_ref, options)?))
            }
            None => Ok(None),
        }
    }

    /// Compute files changed between a base ref and HEAD using in-process gix tree diff.
    ///
    /// Resolves both refs to their commit trees and uses the low-level
    /// [`gix_diff::tree`] API to walk changes by OID comparison only — no blob
    /// diffing, no rename tracking. This avoids the ~150ms overhead of spawning
    /// a `git diff` subprocess.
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
        self.ensure_repo(root)?;
        let repo = self.repo.as_ref().expect("repo was just ensured");

        // Resolve base ref and HEAD to tree objects.
        let base_id = repo
            .rev_parse_single(base_ref)
            .map_err(|_| DiscoveryError::InvalidBaseRef {
                ref_name: base_ref.to_string(),
                reason: format!("cannot resolve '{base_ref}'"),
            })?
            .detach();

        let head_id = repo
            .rev_parse_single("HEAD")
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?
            .detach();

        let base_tree = repo
            .find_object(base_id)
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?
            .peel_to_tree()
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?;

        let head_tree = repo
            .find_object(head_id)
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?
            .peel_to_tree()
            .map_err(|e| DiscoveryError::Git(Box::new(e)))?;

        // Low-level tree diff: compares entries by OID only, no blob diffing.
        let mut recorder = gix_diff::tree::Recorder::default();
        gix_diff::tree(
            gix_object::TreeRefIter::from_bytes(&base_tree.data),
            gix_object::TreeRefIter::from_bytes(&head_tree.data),
            gix_diff::tree::State::default(),
            &repo.objects,
            &mut recorder,
        )
        .map_err(|e| DiscoveryError::Git(Box::new(e)))?;

        // Collect non-tree changes as absolute paths.
        use gix_diff::tree::recorder::Change as RecChange;
        let files: Vec<PathBuf> = recorder
            .records
            .iter()
            .filter_map(|change| {
                let (path, mode) = match change {
                    RecChange::Addition {
                        path, entry_mode, ..
                    } => (path, entry_mode),
                    RecChange::Deletion {
                        path, entry_mode, ..
                    } => (path, entry_mode),
                    RecChange::Modification {
                        path, entry_mode, ..
                    } => (path, entry_mode),
                };
                // Skip tree (directory) entries — only collect file-level changes.
                if mode.is_tree() {
                    return None;
                }
                let rel = gix::path::from_bstr(gix::bstr::BStr::new(path.as_slice()));
                Some(root.join(rel))
            })
            .collect();

        Ok(apply_filters(files, root, options))
    }

    /// Collect tracked files from the cached git index.
    ///
    /// Uses [`Self::ensure_index`] to obtain a potentially-cached index,
    /// then iterates its entries to produce a list of absolute paths.
    fn collect_tracked_files(&mut self, root: &Path) -> Result<Vec<PathBuf>, DiscoveryError> {
        let index = self.ensure_index(root)?;

        let mut files: Vec<PathBuf> = Vec::with_capacity(index.entries().len());
        for entry in index.entries() {
            let path_bstr = entry.path(index);
            let rel_path = PathBuf::from(path_bstr.to_string());
            files.push(root.join(rel_path));
        }

        Ok(files)
    }

    /// Finds the git repository root from any directory within a repo.
    ///
    /// Opens the repository via `gix::discover` which walks up the directory
    /// tree to find the `.git` directory, then returns the canonicalized
    /// working directory path. Returns [`DiscoveryError::Git`] if the
    /// directory is not inside a git repository.
    pub fn find_git_root(dir: &Path) -> Result<PathBuf, DiscoveryError> {
        let repo = gix::discover(dir).map_err(|e| DiscoveryError::Git(Box::new(e)))?;
        let work_dir = repo
            .work_dir()
            .ok_or_else(|| DiscoveryError::Git("bare repository has no working directory".into()))?
            .to_path_buf();
        std::fs::canonicalize(&work_dir).map_err(DiscoveryError::Io)
    }

    /// Detects the default branch of the repository (`main` or `master`).
    ///
    /// Checks local branch refs — returns `"main"` if it exists, otherwise
    /// falls back to `"master"`.
    pub fn detect_default_branch(root: &Path) -> Result<String, DiscoveryError> {
        let repo = gix::open(root).map_err(|e| DiscoveryError::Git(Box::new(e)))?;
        if repo.find_reference("refs/heads/main").is_ok() {
            return Ok("main".to_string());
        }
        Ok("master".to_string())
    }

    /// Computes the merge-base (common ancestor) between HEAD and a branch.
    ///
    /// Uses `git merge-base HEAD <branch>` subprocess because the gix
    /// merge-base API is complex and version-sensitive.
    pub fn compute_merge_base(root: &Path, branch: &str) -> Result<String, DiscoveryError> {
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

    /// Collects uncommitted changes (staged + unstaged) relative to HEAD.
    ///
    /// Runs `git diff --name-only HEAD` subprocess and returns absolute paths.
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

    /// Computes all changed files: committed since merge-base + uncommitted + untracked.
    ///
    /// Auto-detects the default branch if `base_branch` is `None`. Combines:
    /// 1. Committed changes between merge-base and HEAD (gix tree diff)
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
                base_ref: Some(merge_base),
                ..Default::default()
            };
            if let Ok(Some(committed)) = discoverer.maybe_compute_changed(root, &options) {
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

/// Collect untracked, non-ignored files from the working tree using gix dirwalk.
///
/// Opens a fresh repository handle and uses the dirwalk API to enumerate
/// files that are present on disk but not tracked by git, respecting
/// `.gitignore` rules.
fn collect_untracked_files(root: &Path) -> Result<Vec<PathBuf>, DiscoveryError> {
    let repo = gix::open(root).map_err(|e| DiscoveryError::Git(Box::new(e)))?;
    let index = repo
        .index_or_empty()
        .map_err(|e| DiscoveryError::Git(Box::new(e)))?;
    let dw_options = repo
        .dirwalk_options()
        .map_err(|e| DiscoveryError::Git(Box::new(e)))?
        .emit_untracked(gix::dir::walk::EmissionMode::Matching);
    let iter = repo
        .dirwalk_iter(
            index,
            std::iter::empty::<gix::bstr::BString>(),
            Default::default(),
            dw_options,
        )
        .map_err(|e| DiscoveryError::Git(Box::new(e)))?;
    let mut files = Vec::new();
    for item in iter {
        let item = item.map_err(|e| DiscoveryError::Git(Box::new(e)))?;
        if item.entry.status == gix::dir::entry::Status::Untracked {
            let rel = gix::path::from_bstr(item.entry.rela_path);
            files.push(root.join(rel));
        }
    }
    Ok(files)
}

/// Read the stat identity (mtime + size) of `.git/index` at `root`.
///
/// Returns `None` if the file does not exist or its metadata cannot be read.
fn index_stat(root: &Path) -> Option<IndexStat> {
    let meta = std::fs::metadata(root.join(".git/index")).ok()?;
    Some(IndexStat {
        mtime: meta.modified().ok()?,
        size: meta.len(),
    })
}
