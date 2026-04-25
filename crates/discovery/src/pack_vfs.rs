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

use std::collections::HashMap;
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
    /// Best for cold-cache scenarios (CI, fresh clone) where the working
    /// tree matches HEAD and all files can be served from packs.
    pub fn from_head(root: &Path) -> Option<Self> {
        let odb = GitOdb::open(root)?;
        let head_oid = odb.resolve_ref("HEAD")?;
        let oid_map = odb.collect_tree_oids(&head_oid)?;
        Some(Self {
            odb,
            oid_map,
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

    fn is_file(&self, path: &Path) -> bool {
        self.fallback.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.fallback.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.fallback.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.fallback.file_size(path)
    }
}
