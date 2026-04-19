//! Virtual filesystem abstraction for decoupling file I/O from business logic.
//!
//! The [`Vfs`] trait provides a minimal surface for reading files and checking
//! path existence. Two implementations are provided:
//!
//! - [`OsFs`]: zero-size struct that delegates to `std::fs` — the production default.
//! - [`MemoryFs`]: `HashMap`-backed in-memory filesystem for testing without disk I/O.
//!
//! The trait is object-safe so callers can use `&dyn Vfs` without infecting
//! call sites with generics.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

/// Filesystem abstraction for reading files and checking path existence.
///
/// Implementations provide the I/O layer that the parser, resolver, and graph
/// engine use to access source files. The trait is object-safe — pass it as
/// `&dyn Vfs` to avoid generic type propagation.
///
/// The `Send + Sync` bounds allow `&dyn Vfs` to be shared across rayon worker
/// threads during parallel fact collection. Both built-in implementations
/// (`OsFs` and `MemoryFs`) are safe to share immutably from multiple threads.
pub trait Vfs: Send + Sync {
    /// Reads the entire contents of a file as a UTF-8 string.
    fn read_to_string(&self, path: &Path) -> io::Result<String>;

    /// Reads the entire contents of a file as raw bytes.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// Returns `true` if `path` points to an existing regular file.
    fn is_file(&self, path: &Path) -> bool;

    /// Returns `true` if `path` points to an existing directory.
    fn is_dir(&self, path: &Path) -> bool;

    /// Lists immediate children of a directory.
    ///
    /// Returns a `Vec<PathBuf>` containing the full paths of files and
    /// directories directly inside `dir`. The order is unspecified.
    /// Returns `io::ErrorKind::NotFound` when `dir` does not exist.
    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>>;

    /// Returns the size of a file in bytes without reading its content.
    ///
    /// Uses filesystem metadata on real filesystems, making it far cheaper
    /// than reading the full file when only the size is needed (e.g. to
    /// skip oversized files before committing to a full read + parse).
    fn file_size(&self, path: &Path) -> io::Result<u64>;

    /// Reads at most `max_bytes` from the beginning of a file as a UTF-8 string.
    ///
    /// Used by the fact extraction pipeline to read just the header portion
    /// of oversized files without loading the entire content into memory.
    /// Falls back to `read_to_string` + truncation by default.
    fn read_prefix(&self, path: &Path, max_bytes: usize) -> io::Result<String> {
        let full = self.read_to_string(path)?;
        Ok(full[..full.len().min(max_bytes)].to_string())
    }
}

/// Production filesystem implementation that delegates to `std::fs`.
///
/// Zero-size struct with no state — instantiate as `OsFs` (unit struct).
/// Every method is a thin wrapper around the corresponding `std::fs` or
/// `std::path::Path` function.
pub struct OsFs;

impl Vfs for OsFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            entries.push(entry?.path());
        }
        Ok(entries)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        std::fs::metadata(path).map(|m| m.len())
    }

    /// Reads at most `max_bytes` from the beginning of a file as UTF-8.
    ///
    /// Uses `Read::take` to avoid reading the entire file into memory,
    /// which is important for oversized dist files where only the header
    /// (first few KB) is needed by collectors.
    fn read_prefix(&self, path: &Path, max_bytes: usize) -> io::Result<String> {
        use std::io::Read;
        let file = std::fs::File::open(path)?;
        let mut buf = String::new();
        file.take(max_bytes as u64).read_to_string(&mut buf)?;
        Ok(buf)
    }
}

/// In-memory filesystem for testing without touching the real disk.
///
/// Files are stored as `HashMap<PathBuf, String>`. Directories are derived
/// implicitly from file path parents, plus any explicitly added via
/// [`add_dir`](Self::add_dir). This is a public API so downstream crates
/// (resolver, graph, napi) can use it in their test suites.
///
/// # Example
///
/// ```
/// use std::path::Path;
/// use soll_core::vfs::{MemoryFs, Vfs};
///
/// let mut fs = MemoryFs::new();
/// fs.add_file("src/index.ts", "export const x = 1;");
///
/// assert!(fs.is_file(Path::new("src/index.ts")));
/// assert!(fs.is_dir(Path::new("src")));
/// assert_eq!(fs.read_to_string(Path::new("src/index.ts")).unwrap(), "export const x = 1;");
/// ```
pub struct MemoryFs {
    /// File contents keyed by path.
    files: HashMap<PathBuf, String>,
    /// Explicitly registered directories (in addition to implicit parents of files).
    dirs: HashSet<PathBuf>,
}

impl MemoryFs {
    /// Creates an empty in-memory filesystem.
    pub fn new() -> Self {
        Self {
            files: HashMap::new(),
            dirs: HashSet::new(),
        }
    }

    /// Adds a file with the given content to the in-memory filesystem.
    ///
    /// All parent directories are implicitly created (they will return
    /// `true` from [`is_dir`](Vfs::is_dir)).
    pub fn add_file(&mut self, path: &str, content: &str) {
        let path_buf = PathBuf::from(path);
        // Register all parent directories implicitly.
        let mut ancestor = path_buf.parent();
        while let Some(dir) = ancestor {
            if dir.as_os_str().is_empty() {
                break;
            }
            self.dirs.insert(dir.to_path_buf());
            ancestor = dir.parent();
        }
        self.files.insert(path_buf, content.to_string());
    }

    /// Adds a file with the given content using a [`Path`] reference.
    ///
    /// Convenience wrapper around [`add_file`](Self::add_file) for callers
    /// that already hold a `PathBuf` or `&Path` rather than a `&str`.
    /// All parent directories are implicitly created.
    pub fn add(&mut self, path: &Path, content: &str) {
        let path_str = path.to_string_lossy();
        self.add_file(path_str.as_ref(), content);
    }

    /// Removes a file from the in-memory filesystem.
    ///
    /// Returns `true` if the file existed and was removed.
    /// Parent directories are not cleaned up.
    pub fn remove_file(&mut self, path: &str) -> bool {
        self.files.remove(&PathBuf::from(path)).is_some()
    }

    /// Explicitly registers a directory path.
    ///
    /// This is useful for directories that contain no files but need to
    /// satisfy `is_dir` checks. All parent directories are also registered.
    pub fn add_dir(&mut self, path: &str) {
        let path_buf = PathBuf::from(path);
        self.dirs.insert(path_buf.clone());
        // Register all parent directories.
        let mut ancestor = path_buf.parent();
        while let Some(dir) = ancestor {
            if dir.as_os_str().is_empty() {
                break;
            }
            self.dirs.insert(dir.to_path_buf());
            ancestor = dir.parent();
        }
    }
}

impl Default for MemoryFs {
    fn default() -> Self {
        Self::new()
    }
}

use super::path::normalize_path;

/// Alias for [`normalize_path`] used by [`MemoryFs`] implementations.
fn normalize(path: &Path) -> PathBuf {
    normalize_path(path)
}

impl Vfs for MemoryFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        let key = normalize(path);
        self.files.get(&key).cloned().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{}: not found", path.display()),
            )
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let key = normalize(path);
        self.files
            .get(&key)
            .map(|s| s.as_bytes().to_vec())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{}: not found", path.display()),
                )
            })
    }

    fn is_file(&self, path: &Path) -> bool {
        self.files.contains_key(&normalize(path))
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.dirs.contains(&normalize(path))
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let norm_dir = normalize(dir);
        if !self.dirs.contains(&norm_dir) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{}: not a directory", dir.display()),
            ));
        }
        let mut children = HashSet::new();
        // Collect files whose parent is `dir`.
        for path in self.files.keys() {
            if path.parent() == Some(norm_dir.as_path()) {
                children.insert(path.clone());
            }
        }
        // Collect sub-directories whose parent is `dir`.
        for d in &self.dirs {
            if d.parent() == Some(norm_dir.as_path()) && d != &norm_dir {
                children.insert(d.clone());
            }
        }
        Ok(children.into_iter().collect())
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        let key = normalize(path);
        self.files.get(&key).map(|s| s.len() as u64).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{}: not found", path.display()),
            )
        })
    }
}
