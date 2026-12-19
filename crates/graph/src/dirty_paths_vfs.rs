use std::io;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use soll_core::vfs::{OsFs, Vfs};

pub struct DirtyPathsVfs<'a> {
    inner: &'a dyn Vfs,
    root: PathBuf,
    dirty: FxHashSet<String>,
}

impl<'a> DirtyPathsVfs<'a> {
    pub fn new(inner: &'a dyn Vfs, root: PathBuf, dirty: FxHashSet<String>) -> Self {
        Self { inner, root, dirty }
    }

    fn is_dirty(&self, path: &Path) -> bool {
        path.strip_prefix(&self.root)
            .is_ok_and(|relative| self.dirty.contains(relative.to_string_lossy().as_ref()))
    }
}

impl Vfs for DirtyPathsVfs<'_> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        if self.is_dirty(path) {
            OsFs.read_to_string(path)
        } else {
            self.inner.read_to_string(path)
        }
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if self.is_dirty(path) {
            OsFs.read(path)
        } else {
            self.inner.read(path)
        }
    }

    fn is_file(&self, path: &Path) -> bool {
        if self.is_dirty(path) {
            OsFs.is_file(path)
        } else {
            self.inner.is_file(path)
        }
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.inner.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        if self.is_dirty(path) {
            OsFs.file_size(path)
        } else {
            self.inner.file_size(path)
        }
    }

    fn read_prefix(&self, path: &Path, max_bytes: usize) -> io::Result<String> {
        if self.is_dirty(path) {
            OsFs.read_prefix(path, max_bytes)
        } else {
            self.inner.read_prefix(path, max_bytes)
        }
    }
}
