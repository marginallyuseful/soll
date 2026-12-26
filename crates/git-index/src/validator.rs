//! Cache validation against the Git index.
//!
//! `CacheValidator` determines per-file tier-1 cache eligibility by combining
//! two orthogonal signals:
//!
//! 1. **OID diffing** — the 20-byte object ID recorded in the current index is
//!    compared against the snapshot stored in the soll cache.  A mismatch
//!    means the file was staged or committed since the last cache write.
//!
//! 2. **Filesystem stat validation** — even when OIDs agree, the working-tree
//!    copy may have been modified without a `git add`.  `IndexStat::matches`
//!    checks file size and mtime against the index stat recorded at staging
//!    time, mirroring the same heuristic `git status` uses.
//!
//! Combining both signals keeps false-negatives (stale cache hits) at zero
//! while avoiding expensive re-hashing of unchanged files.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use bstr::BString;
use rustc_hash::FxHashSet;

use crate::blob_oid::file_has_blob_oid;
use crate::parse::{GitIndex, IndexEntry, IndexStat};
use crate::racy_record::{filesystem_clock, stamp_of, FileStamp, RacyRecord, Tick};

// ── Public API ────────────────────────────────────────────────────────────────

/// Validates soll parse-cache entries against the current Git index.
///
/// # Construction
///
/// ```rust,ignore
/// let current = GitIndex::parse(&index_bytes).unwrap();
/// let validator = CacheValidator::new(&current, &stored_oids);
/// ```
///
/// # Usage
///
/// Call [`CacheValidator::is_unchanged`] for each file you want to look up in
/// the tier-1 cache.  When it returns `true` the cached parse result is still
/// valid; when it returns `false` you must re-parse and re-cache.
pub struct CacheValidator {
    /// Workspace-relative paths whose index OID differs from the stored
    /// snapshot.  Membership here means the file was staged or committed since
    /// the last cache write — it is *definitely* changed.
    changed_oids: FxHashSet<BString>,
    /// Current index stat fields keyed by workspace-relative path.
    ///
    /// Used in the second validation step: even when OIDs agree, the
    /// working-tree file may have been modified without a `git add`.
    index_stats: HashMap<BString, IndexStat>,
    racy_oids: HashMap<BString, [u8; 20]>,
    stat_scan: Option<FxHashSet<BString>>,
    symlinks: FxHashSet<BString>,
}

impl CacheValidator {
    /// Build a validator by diffing current index OIDs against stored OIDs.
    ///
    /// `current_index` is the freshly parsed `.git/index`.  `stored_oids` is
    /// the OID snapshot previously persisted by the soll cache layer,
    /// mapping workspace-relative path strings to 20-byte object identifiers.
    ///
    /// Any path whose current OID differs from the stored OID is added to the
    /// `changed_oids` set and will fail `is_unchanged` immediately.
    pub fn new(current_index: &GitIndex, stored_oids: &HashMap<String, [u8; 20]>) -> Self {
        let mut changed_oids = FxHashSet::default();
        let mut index_stats = HashMap::with_capacity(current_index.len());
        let mut racy_oids = HashMap::new();

        for entry in current_index.entries() {
            // Record the stat unconditionally — needed for unstaged-change detection.
            index_stats.insert(entry.path.clone(), entry.stat);
            if current_index.is_racy(&entry.stat) {
                racy_oids.insert(entry.path.clone(), entry.oid);
            }

            // Look up the stored OID for this path.
            let path_str = entry.path.to_string();
            match stored_oids.get(&path_str) {
                Some(stored) if stored == &entry.oid => {
                    // OIDs agree — this path is not in the changed set.
                }
                _ => {
                    // Either the path is new (not in stored snapshot) or the
                    // OID has changed since the last cache write.
                    changed_oids.insert(entry.path.clone());
                }
            }
        }

        CacheValidator {
            changed_oids,
            index_stats,
            racy_oids,
            stat_scan: None,
            symlinks: current_index.symlink_paths().iter().cloned().collect(),
        }
    }

    pub fn apply_scan(&mut self, index: &GitIndex, scan: &WorkingTreeScan) {
        self.stat_scan = Some(scan.mismatched_paths(index).cloned().collect());
    }

    pub fn mark_changed<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>) {
        for path in paths {
            self.changed_oids.insert(BString::from(path));
        }
    }

    /// Returns `true` if any file's git index OID differs from the stored snapshot.
    ///
    /// This is a fast O(1) check that avoids the full [`CacheValidator::is_unchanged`]
    /// computation (which stats every file on disk).  Use it to gate the graph cache
    /// check: if no OIDs changed, the graph cache is guaranteed valid without further
    /// work.
    pub fn has_oid_changes(&self) -> bool {
        !self.changed_oids.is_empty()
    }

    /// Returns `true` when every path with a changed index OID is in `paths`.
    ///
    /// A caller that already knows the set of dirty paths uses this to check
    /// that the stored snapshot differs from the index at no other path.
    pub fn oid_changes_within(&self, paths: &FxHashSet<String>) -> bool {
        self.changed_oids
            .iter()
            .all(|path| paths.contains(String::from_utf8_lossy(path.as_slice()).as_ref()))
    }

    /// Check if a file is eligible for tier-1 cache lookup.
    ///
    /// Returns `true` only when **both** conditions hold:
    ///
    /// 1. The file's index OID matches the stored OID (no committed/staged
    ///    changes since the last cache write).
    /// 2. The file's filesystem stat matches the index stat recorded at `git
    ///    add` time (no unstaged modifications in the working tree).
    ///
    /// `abs_path` is the absolute path to the file on disk.  `root` is the
    /// workspace root used to derive the index-relative path.
    ///
    /// Returns `false` for untracked files, deleted files, or any path that
    /// cannot be stripped relative to `root`.
    pub fn is_unchanged(&self, abs_path: &Path, root: &Path) -> bool {
        // Step 1: derive the workspace-relative path.
        let rel = match abs_path.strip_prefix(root) {
            Ok(r) => r,
            Err(_) => return false,
        };

        // Convert to a byte string for index lookups (paths may be non-UTF-8).
        let rel_bstr = BString::from(rel.to_string_lossy().as_bytes());

        if self.symlinks.contains(&rel_bstr) {
            return false;
        }

        // Step 2: OID check — if the path is in the changed set it's stale.
        if self.changed_oids.contains(&rel_bstr) {
            return false;
        }

        // Step 3: stat lookup — untracked files are not in the index.
        let index_stat = match self.index_stats.get(&rel_bstr) {
            Some(s) => s,
            None => return false,
        };

        if let Some(stat_differs) = &self.stat_scan {
            return !stat_differs.contains(&rel_bstr);
        }

        // Step 4: filesystem stat — deleted or unreadable files are stale.
        let meta = match std::fs::symlink_metadata(abs_path) {
            Ok(m) => m,
            Err(_) => return false,
        };

        // Step 5: compare size + mtime.
        index_stat.matches(&meta)
            && self
                .racy_oids
                .get(&rel_bstr)
                .is_none_or(|oid| file_has_blob_oid(abs_path, oid))
    }
}

pub struct WorkingTreeScan {
    matches: Vec<bool>,
    hashed: usize,
}

impl WorkingTreeScan {
    pub fn all_match(&self) -> bool {
        self.matches.iter().all(|matches| *matches)
    }

    pub fn hashed_entries(&self) -> usize {
        self.hashed
    }

    pub fn mismatched_paths<'a>(
        &'a self,
        index: &'a GitIndex,
    ) -> impl Iterator<Item = &'a BString> + 'a {
        index
            .entries()
            .iter()
            .zip(self.matches.iter())
            .filter(|(_, matches)| !**matches)
            .map(|(entry, _)| &entry.path)
    }
}

struct EntryCheck {
    matches: bool,
    hashed: bool,
    verified: Option<FileStamp>,
}

impl EntryCheck {
    const MISMATCH: EntryCheck = EntryCheck {
        matches: false,
        hashed: false,
        verified: None,
    };
    const CLEAN: EntryCheck = EntryCheck {
        matches: true,
        hashed: false,
        verified: None,
    };
}

struct Recording<'a> {
    dir: &'a Path,
    known: RacyRecord,
    clock: OnceLock<Option<Tick>>,
}

impl Recording<'_> {
    fn clock(&self) -> Option<Tick> {
        *self.clock.get_or_init(|| filesystem_clock(self.dir))
    }
}

pub fn scan_working_tree(index: &GitIndex, root: &Path) -> WorkingTreeScan {
    scan_entries(index, root, None).0
}

pub fn scan_working_tree_recorded(
    index: &GitIndex,
    root: &Path,
    record_dir: &Path,
) -> WorkingTreeScan {
    let Some(known) = RacyRecord::load(record_dir, index) else {
        return scan_working_tree(index, root);
    };
    let recording = Recording {
        dir: record_dir,
        known,
        clock: OnceLock::new(),
    };
    let (scan, checks) = scan_entries(index, root, Some(&recording));
    let newly_verified = checks
        .iter()
        .any(|check| check.hashed && check.verified.is_some());
    if newly_verified {
        if let Some(mut record) = RacyRecord::for_index(index) {
            for (entry, check) in index.entries().iter().zip(&checks) {
                if let Some(stamp) = check.verified {
                    record.insert(entry.path.clone(), stamp, entry.oid);
                }
            }
            record.save(record_dir);
        }
    }
    scan
}

fn scan_entries(
    index: &GitIndex,
    root: &Path,
    recording: Option<&Recording<'_>>,
) -> (WorkingTreeScan, Vec<EntryCheck>) {
    let entries = index.entries();
    if entries.is_empty() {
        return (
            WorkingTreeScan {
                matches: Vec::new(),
                hashed: 0,
            },
            Vec::new(),
        );
    }
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8);
    let chunk = entries.len().div_ceil(threads);
    let checks = std::thread::scope(|scope| {
        let handles: Vec<_> = entries
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .map(|entry| check_entry(index, entry, root, recording))
                        .collect::<Vec<EntryCheck>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap_or_default())
            .collect::<Vec<EntryCheck>>()
    });
    if checks.len() != entries.len() {
        return (
            WorkingTreeScan {
                matches: vec![false; entries.len()],
                hashed: 0,
            },
            Vec::new(),
        );
    }
    let scan = WorkingTreeScan {
        matches: checks.iter().map(|check| check.matches).collect(),
        hashed: checks.iter().filter(|check| check.hashed).count(),
    };
    (scan, checks)
}

fn content_may_be_unchanged(stat: &IndexStat, meta: &std::fs::Metadata) -> bool {
    meta.is_file() && (stat.size == 0 || meta.len() == u64::from(stat.size))
}

fn check_entry(
    index: &GitIndex,
    entry: &IndexEntry,
    root: &Path,
    recording: Option<&Recording<'_>>,
) -> EntryCheck {
    let rel = String::from_utf8_lossy(entry.path.as_slice());
    let path = root.join(rel.as_ref());
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return EntryCheck::MISMATCH;
    };
    let stat_matches = entry.stat.matches(&meta);
    if stat_matches && !index.is_racy(&entry.stat) {
        return EntryCheck::CLEAN;
    }
    if !stat_matches && !content_may_be_unchanged(&entry.stat, &meta) {
        return EntryCheck::MISMATCH;
    }
    let Some(recording) = recording else {
        return EntryCheck {
            matches: file_has_blob_oid(&path, &entry.oid),
            hashed: true,
            verified: None,
        };
    };
    let stamp = stamp_of(&meta);
    if recording.known.is_verified(&entry.path, &stamp, &entry.oid) {
        return EntryCheck {
            matches: true,
            hashed: false,
            verified: Some(stamp),
        };
    }
    let clock = recording.clock();
    let matches = file_has_blob_oid(&path, &entry.oid);
    let unchanged_while_hashing =
        std::fs::symlink_metadata(&path).is_ok_and(|after| stamp_of(&after) == stamp);
    let older_than_clock = clock.is_some_and(|tick| stamp.is_older_than(tick));
    EntryCheck {
        matches,
        hashed: true,
        verified: (matches && unchanged_while_hashing && older_than_clock).then_some(stamp),
    }
}
