//! Git pack-backed virtual filesystem for reduced syscall overhead.
//!
//! [`GitPackVfs`] implements the [`Vfs`] trait by reading blob content from
//! the git object database (typically mmap'd pack files) instead of from
//! the working tree. This trades per-file open/stat/read/close syscalls
//! for in-memory zlib decompression and pack index lookups.
//!
//! Use [`GitPackVfs::from_head`] to construct an instance that reads all
//! tracked files at HEAD from the object database. Files not in the OID
//! map (untracked, dirty, or missing from packs) fall back to [`OsFs`].

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use soll_core::vfs::{OsFs, Vfs};
use soll_git_odb::{GitOdb, ObjectKind};

/// VFS that reads blob content from git pack files via mmap'd object database.
///
/// For tracked files whose OID is known, reads directly from pack files
/// (no open/stat/read/close syscall per file). Falls back to [`OsFs`] for
/// paths not in the OID map (untracked or dirty files).
///
/// Beyond content reads, the OID map accelerates metadata operations:
/// - [`is_file`](Vfs::is_file) — O(1) hash lookup for tracked files
/// - [`file_size`](Vfs::file_size) — reads size from pack header without
///   full blob decompression for base objects
/// - [`is_dir`](Vfs::is_dir) — O(1) lookup in a pre-computed directory set
///
/// # Thread safety
///
/// `GitOdb` is implicitly `Send + Sync` — its pack data is memory-mapped
/// and all reads are stateless. Concurrent `read_to_string` calls from
/// rayon worker threads are safe.
pub struct GitPackVfs {
    /// Git object database handle (packs mmap'd at construction time).
    odb: GitOdb,
    /// Root-relative path (forward-slash separated) to 20-byte blob OID.
    oid_map: HashMap<String, [u8; 20]>,
    /// Pre-computed set of directory paths that contain tracked files.
    ///
    /// Built from `oid_map` keys by collecting every ancestor directory.
    /// Enables O(1) `is_dir` lookups without stat syscalls.
    dirs: HashSet<String>,
    /// Workspace root for converting absolute paths to root-relative.
    root: PathBuf,
    /// Fallback for untracked/dirty/missing paths.
    fallback: OsFs,
}

impl GitPackVfs {
    /// Build a pack VFS from HEAD's commit tree.
    ///
    /// Opens the git object database, resolves HEAD, and walks the tree to
    /// build a map of every tracked file path to its blob OID. Returns
    /// `None` if the repository cannot be opened, HEAD cannot be resolved,
    /// or the tree walk fails.
    ///
    /// Also pre-computes a directory set from the tracked file paths so
    /// that [`is_dir`](Vfs::is_dir) can answer without stat syscalls.
    ///
    /// Best for cold-cache scenarios (CI, fresh clone) where the working
    /// tree matches HEAD and all files can be served from packs.
    pub fn from_head(root: &Path) -> Option<Self> {
        let odb = GitOdb::open(root)?;
        let head_oid = odb.resolve_ref("HEAD")?;
        let oid_map = odb.collect_tree_oids(&head_oid)?;
        let dirs = build_dir_set(&oid_map);
        Some(Self {
            odb,
            oid_map,
            dirs,
            root: root.to_path_buf(),
            fallback: OsFs,
        })
    }

    /// Convert an absolute path to a root-relative forward-slash string.
    ///
    /// Returns `None` if the path is not under `self.root`.
    fn to_relative(&self, path: &Path) -> Option<String> {
        let stripped = path.strip_prefix(&self.root).ok()?;
        // `collect_tree_oids` returns forward-slash paths. On Unix,
        // `to_string_lossy` already uses `/`, but replace just in case.
        Some(stripped.to_string_lossy().replace('\\', "/"))
    }
}

/// Build a set of all directory paths that contain at least one tracked file.
///
/// For each file path in the OID map, walks up the path components and
/// inserts every ancestor directory. Uses an early-exit optimisation:
/// once an already-seen directory is encountered, all its ancestors are
/// guaranteed to be in the set too.
fn build_dir_set(oid_map: &HashMap<String, [u8; 20]>) -> HashSet<String> {
    let mut dirs = HashSet::new();
    for path in oid_map.keys() {
        let mut rest = path.as_str();
        while let Some(slash) = rest.rfind('/') {
            let dir = &rest[..slash];
            if !dirs.insert(dir.to_string()) {
                break; // already seen this dir and all its parents
            }
            rest = dir;
        }
    }
    dirs
}

impl Vfs for GitPackVfs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        if let Some(rel) = self.to_relative(path) {
            if let Some(oid) = self.oid_map.get(&rel) {
                if let Some(obj) = self.odb.read_object(oid) {
                    if obj.kind == ObjectKind::Blob {
                        return String::from_utf8(obj.data)
                            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e));
                    }
                }
            }
        }
        self.fallback.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if let Some(rel) = self.to_relative(path) {
            if let Some(oid) = self.oid_map.get(&rel) {
                if let Some(obj) = self.odb.read_object(oid) {
                    if obj.kind == ObjectKind::Blob {
                        return Ok(obj.data);
                    }
                }
            }
        }
        self.fallback.read(path)
    }

    /// Check file existence via OID map before falling back to a stat syscall.
    ///
    /// If the path maps to a tracked blob at HEAD, returns `true` with zero
    /// I/O. Untracked files still fall through to the OS.
    fn is_file(&self, path: &Path) -> bool {
        if let Some(rel) = self.to_relative(path) {
            if self.oid_map.contains_key(&rel) {
                return true;
            }
        }
        self.fallback.is_file(path)
    }

    /// Check directory existence via the pre-computed directory set.
    ///
    /// If the path matches a directory that contains tracked files, returns
    /// `true` with zero I/O. Directories containing only untracked files
    /// still fall through to the OS.
    fn is_dir(&self, path: &Path) -> bool {
        if let Some(rel) = self.to_relative(path) {
            if self.dirs.contains(&rel) {
                return true;
            }
        }
        self.fallback.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.fallback.read_dir(dir)
    }

    /// Return file size from the git object database without a stat syscall.
    ///
    /// For tracked files, reads the decompressed size from the pack object
    /// header. For base objects this is O(1) — no zlib decompression at all.
    /// Falls back to OS metadata for untracked/dirty files.
    fn file_size(&self, path: &Path) -> io::Result<u64> {
        if let Some(rel) = self.to_relative(path) {
            if let Some(oid) = self.oid_map.get(&rel) {
                if let Some(size) = self.odb.read_object_size(oid) {
                    return Ok(size);
                }
            }
        }
        self.fallback.file_size(path)
    }
}
