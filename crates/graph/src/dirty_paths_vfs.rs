use std::io;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use soll_core::vfs::{OsFs, Vfs};

pub struct DirtyPathsVfs<'a> {
    inner: &'a dyn Vfs,
    root: PathBuf,
    dirty: FxHashSet<String>,
    dirty_dirs: FxHashSet<String>,
}

impl<'a> DirtyPathsVfs<'a> {
    pub fn new(inner: &'a dyn Vfs, root: PathBuf, dirty: FxHashSet<String>) -> Self {
        let mut dirty_dirs = FxHashSet::default();
        for path in &dirty {
            let mut ancestor = Path::new(path).parent();
            while let Some(dir) = ancestor {
                if !dirty_dirs.insert(dir.to_string_lossy().into_owned()) {
                    break;
                }
                ancestor = dir.parent();
            }
        }
        Self {
            inner,
            root,
            dirty,
            dirty_dirs,
        }
    }

    fn has_dirty_descendant(&self, dir: &Path) -> bool {
        dir.strip_prefix(&self.root).is_ok_and(|relative| {
            self.dirty_dirs
                .contains(relative.to_string_lossy().as_ref())
        })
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
        if self.has_dirty_descendant(path) {
            OsFs.is_dir(path)
        } else {
            self.inner.is_dir(path)
        }
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        if self.has_dirty_descendant(dir) {
            OsFs.read_dir(dir)
        } else {
            self.inner.read_dir(dir)
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::vfs::MemoryFs;

    fn head_with_two_directories(root: &Path) -> MemoryFs {
        let mut head = MemoryFs::new();
        head.add(&root.join("src/util/index.ts"), "export const u = 1;\n");
        head.add(&root.join("src/clean/index.ts"), "export const c = 1;\n");
        head.add(&root.join("src/main.ts"), "export const m = 1;\n");
        head
    }

    fn working_tree_without_the_util_directory(root: &Path) {
        std::fs::create_dir_all(root.join("src/clean")).unwrap();
        std::fs::write(root.join("src/clean/index.ts"), "export const c = 1;\n").unwrap();
        std::fs::write(root.join("src/main.ts"), "export const m = 1;\n").unwrap();
    }

    fn dirty(paths: &[&str]) -> FxHashSet<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    #[test]
    fn a_directory_whose_last_file_is_deleted_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        working_tree_without_the_util_directory(&root);
        let head = head_with_two_directories(&root);
        let vfs = DirtyPathsVfs::new(&head, root.clone(), dirty(&["src/util/index.ts"]));

        assert!(!vfs.is_dir(&root.join("src/util")));
        assert!(!vfs.is_file(&root.join("src/util/index.ts")));
    }

    #[test]
    fn the_listing_of_a_dirty_directory_omits_the_deleted_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        working_tree_without_the_util_directory(&root);
        let head = head_with_two_directories(&root);
        let vfs = DirtyPathsVfs::new(&head, root.clone(), dirty(&["src/util/index.ts"]));

        let mut listing = vfs.read_dir(&root.join("src")).unwrap();
        listing.sort();
        assert_eq!(
            listing,
            vec![root.join("src/clean"), root.join("src/main.ts")]
        );
    }

    #[test]
    fn a_clean_directory_is_answered_from_the_head_tree() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let head = head_with_two_directories(&root);
        let vfs = DirtyPathsVfs::new(&head, root.clone(), dirty(&["src/util/index.ts"]));

        assert!(vfs.is_dir(&root.join("src/clean")));
    }

    #[test]
    fn a_directory_with_a_new_staged_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("src/added")).unwrap();
        std::fs::write(root.join("src/added/index.ts"), "export const a = 1;\n").unwrap();
        let head = MemoryFs::new();
        let vfs = DirtyPathsVfs::new(&head, root.clone(), dirty(&["src/added/index.ts"]));

        assert!(vfs.is_dir(&root.join("src/added")));
    }
}
