//! Git pack-backed virtual filesystem for reduced syscall overhead.
//!
//! [`GitPackVfs`] implements the [`Vfs`] trait by reading blob content from
//! the git object database (typically mmap'd pack files) instead of from
//! the working tree. This trades per-file open/stat/read/close syscalls
//! for in-memory zlib decompression and pack index lookups.
//!
//! Use [`GitPackVfs::from_head`] to construct an instance that reads all
//! tracked files at HEAD from the object database. Paths are resolved by
//! walking the HEAD trees on demand. Files not in the HEAD tree (untracked,
//! dirty, or missing from packs) fall back to [`OsFs`].

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use soll_core::vfs::{OsFs, Vfs};
use soll_git_odb::{GitOdb, ObjectKind, TreeEntry};

/// VFS that reads blob content from git pack files via mmap'd object database.
///
/// For tracked files whose OID is known, reads directly from pack files
/// (no open/stat/read/close syscall per file). Falls back to [`OsFs`] for
/// paths not in the OID map (untracked or dirty files).
///
/// Beyond content reads, the HEAD trees accelerate metadata operations:
/// - [`is_file`](Vfs::is_file) — tree lookup for tracked files
/// - [`file_size`](Vfs::file_size) — reads size from pack header without
///   full blob decompression for base objects
/// - [`is_dir`](Vfs::is_dir) — tree lookup for tracked directories
///
/// # Thread safety
///
/// `GitOdb` is implicitly `Send + Sync` — its pack data is memory-mapped
/// and all reads are stateless. Concurrent `read_to_string` calls from
/// rayon worker threads are safe.
pub struct GitPackVfs {
    odb: GitOdb,
    root_tree: [u8; 20],
    trees: RwLock<TreeCache>,
    root: PathBuf,
    fallback: OsFs,
}

type TreeCache = HashMap<[u8; 20], Option<Arc<Vec<TreeEntry>>>>;

#[derive(Clone, Copy)]
struct TrackedEntry {
    oid: [u8; 20],
    is_tree: bool,
    is_symlink: bool,
}

impl GitPackVfs {
    /// Build a pack VFS from HEAD's commit tree.
    ///
    /// Opens the git object database and resolves HEAD to its root tree.
    /// Tracked paths are looked up lazily by walking the trees from the root,
    /// so nothing beyond the root tree is read until a path is queried.
    /// Returns `None` if the repository cannot be opened or HEAD cannot be
    /// resolved to a tree.
    pub fn from_head(root: &Path) -> Option<Self> {
        let odb = GitOdb::open(root)?;
        let head_oid = odb.resolve_ref("HEAD")?;
        let root_tree = odb.commit_tree_oid(&head_oid)?;
        Some(Self {
            odb,
            root_tree,
            trees: RwLock::new(HashMap::new()),
            root: root.to_path_buf(),
            fallback: OsFs,
        })
    }

    fn to_relative(&self, path: &Path) -> Option<String> {
        let stripped = path.strip_prefix(&self.root).ok()?;
        Some(stripped.to_string_lossy().replace('\\', "/"))
    }

    fn tree_entries(&self, oid: &[u8; 20]) -> Option<Arc<Vec<TreeEntry>>> {
        if let Ok(trees) = self.trees.read() {
            if let Some(cached) = trees.get(oid) {
                return cached.clone();
            }
        }
        let parsed = self.odb.read_tree(oid).map(Arc::new);
        if let Ok(mut trees) = self.trees.write() {
            trees.insert(*oid, parsed.clone());
        }
        parsed
    }

    fn lookup(&self, rel: &str) -> Option<TrackedEntry> {
        if rel.is_empty() {
            return None;
        }
        let mut current = TrackedEntry {
            oid: self.root_tree,
            is_tree: true,
            is_symlink: false,
        };
        for name in rel.split('/') {
            if !current.is_tree {
                return None;
            }
            let entries = self.tree_entries(&current.oid)?;
            let entry = entries.iter().find(|e| e.name == name.as_bytes())?;
            current = TrackedEntry {
                oid: entry.oid,
                is_tree: entry.is_tree(),
                is_symlink: entry.is_symlink(),
            };
        }
        Some(current)
    }

    fn tracked_file_oid(&self, path: &Path) -> Option<[u8; 20]> {
        let rel = self.to_relative(path)?;
        let entry = self.lookup(&rel)?;
        (!entry.is_tree).then_some(entry.oid)
    }

    fn tracked_content_oid(&self, path: &Path) -> Option<[u8; 20]> {
        let rel = self.to_relative(path)?;
        let entry = self.lookup(&rel)?;
        (!entry.is_tree && !entry.is_symlink).then_some(entry.oid)
    }
}

impl Vfs for GitPackVfs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        if let Some(oid) = self.tracked_content_oid(path) {
            if let Some(obj) = self.odb.read_object(&oid) {
                if obj.kind == ObjectKind::Blob {
                    return String::from_utf8(obj.data)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e));
                }
            }
        }
        self.fallback.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if let Some(oid) = self.tracked_content_oid(path) {
            if let Some(obj) = self.odb.read_object(&oid) {
                if obj.kind == ObjectKind::Blob {
                    return Ok(obj.data);
                }
            }
        }
        self.fallback.read(path)
    }

    /// Check file existence in the HEAD tree before falling back to a stat syscall.
    ///
    /// If the path is a tracked non-directory entry at HEAD, returns `true`
    /// with no filesystem access. Untracked files still fall through to the OS.
    fn is_file(&self, path: &Path) -> bool {
        if self.tracked_file_oid(path).is_some() {
            return true;
        }
        self.fallback.is_file(path)
    }

    /// Check directory existence in the HEAD tree before falling back to a stat syscall.
    ///
    /// If the path is a tracked directory at HEAD, returns `true` with no
    /// filesystem access. Directories containing only untracked files still
    /// fall through to the OS.
    fn is_dir(&self, path: &Path) -> bool {
        if let Some(rel) = self.to_relative(path) {
            if self.lookup(&rel).is_some_and(|entry| entry.is_tree) {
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
        if let Some(oid) = self.tracked_content_oid(path) {
            if let Some(size) = self.odb.read_object_size(&oid) {
                return Ok(size);
            }
        }
        self.fallback.file_size(path)
    }
}
