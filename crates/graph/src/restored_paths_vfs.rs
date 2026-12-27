use std::io;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use soll_core::vfs::Vfs;

/// A file system view in which deleted paths exist again.
///
/// A restored path reads the given content, and its parent directories exist
/// and list it. Every other path comes from the inner view.
pub struct RestoredPathsVfs<'a> {
    inner: &'a dyn Vfs,
    root: PathBuf,
    contents: FxHashMap<String, Vec<u8>>,
    children: FxHashMap<String, FxHashSet<String>>,
}

impl<'a> RestoredPathsVfs<'a> {
    /// Wraps `inner`. `files` are the root-relative restored paths with their content.
    pub fn new(inner: &'a dyn Vfs, root: PathBuf, files: Vec<(String, Vec<u8>)>) -> Self {
        let mut children: FxHashMap<String, FxHashSet<String>> = FxHashMap::default();
        let mut contents = FxHashMap::default();
        for (path, content) in files {
            let mut child = path.clone();
            while let Some((parent, _)) = child.rsplit_once('/') {
                if !children
                    .entry(parent.to_owned())
                    .or_default()
                    .insert(child.clone())
                {
                    break;
                }
                child = parent.to_owned();
            }
            if !child.contains('/') {
                children.entry(String::new()).or_default().insert(child);
            }
            contents.insert(path, content);
        }
        Self {
            inner,
            root,
            contents,
            children,
        }
    }

    fn relative(&self, path: &Path) -> Option<String> {
        let relative = path.strip_prefix(&self.root).ok()?;
        Some(relative.to_string_lossy().replace('\\', "/"))
    }

    fn restored(&self, path: &Path) -> Option<&Vec<u8>> {
        self.contents.get(&self.relative(path)?)
    }
}

impl Vfs for RestoredPathsVfs<'_> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        match self.restored(path) {
            Some(content) => String::from_utf8(content.clone())
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            None => self.inner.read_to_string(path),
        }
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        match self.restored(path) {
            Some(content) => Ok(content.clone()),
            None => self.inner.read(path),
        }
    }

    fn is_file(&self, path: &Path) -> bool {
        self.restored(path).is_some() || self.inner.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.relative(path)
            .is_some_and(|relative| self.children.contains_key(&relative))
            || self.inner.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let restored = self
            .relative(dir)
            .and_then(|relative| self.children.get(&relative));
        let Some(restored) = restored else {
            return self.inner.read_dir(dir);
        };
        let mut listing = self.inner.read_dir(dir).unwrap_or_default();
        let present: FxHashSet<PathBuf> = listing.iter().cloned().collect();
        let mut added: Vec<PathBuf> = restored
            .iter()
            .map(|child| self.root.join(child))
            .filter(|path| !present.contains(path))
            .collect();
        added.sort();
        listing.extend(added);
        Ok(listing)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        match self.restored(path) {
            Some(content) => Ok(content.len() as u64),
            None => self.inner.file_size(path),
        }
    }

    fn read_prefix(&self, path: &Path, max_bytes: usize) -> io::Result<String> {
        match self.restored(path) {
            Some(_) => {
                let full = self.read_to_string(path)?;
                Ok(full[..full.len().min(max_bytes)].to_string())
            }
            None => self.inner.read_prefix(path, max_bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::vfs::MemoryFs;

    fn kept(root: &Path) -> MemoryFs {
        let mut fs = MemoryFs::new();
        fs.add(&root.join("src/kept.ts"), "export const k = 1;\n");
        fs
    }

    fn deleted_files() -> Vec<(String, Vec<u8>)> {
        vec![
            (
                "src/gone/a.ts".to_owned(),
                b"export const a = 1;\n".to_vec(),
            ),
            ("src/gone/deep/b.ts".to_owned(), Vec::new()),
            ("top.json".to_owned(), b"{}".to_vec()),
        ]
    }

    #[test]
    fn a_restored_file_reads_the_restored_content() {
        let root = PathBuf::from("/repo");
        let inner = kept(&root);
        let vfs = RestoredPathsVfs::new(&inner, root.clone(), deleted_files());
        assert_eq!(
            vfs.read_to_string(&root.join("src/gone/a.ts")).unwrap(),
            "export const a = 1;\n"
        );
        assert_eq!(vfs.file_size(&root.join("src/gone/a.ts")).unwrap(), 20);
        assert!(vfs.is_file(&root.join("src/gone/a.ts")));
        assert_eq!(vfs.read(&root.join("src/gone/deep/b.ts")).unwrap(), b"");
    }

    #[test]
    fn a_file_that_was_never_restored_comes_from_the_inner_view() {
        let root = PathBuf::from("/repo");
        let inner = kept(&root);
        let vfs = RestoredPathsVfs::new(&inner, root.clone(), deleted_files());
        assert!(vfs.is_file(&root.join("src/kept.ts")));
        assert!(!vfs.is_file(&root.join("src/other.ts")));
    }

    #[test]
    fn the_directories_above_a_restored_file_exist() {
        let root = PathBuf::from("/repo");
        let inner = kept(&root);
        let vfs = RestoredPathsVfs::new(&inner, root.clone(), deleted_files());
        assert!(vfs.is_dir(&root.join("src/gone")));
        assert!(vfs.is_dir(&root.join("src/gone/deep")));
        assert!(vfs.is_dir(&root.join("src")));
        assert!(!vfs.is_dir(&root.join("elsewhere")));
    }

    #[test]
    fn a_listing_adds_the_restored_children_to_the_inner_listing() {
        let root = PathBuf::from("/repo");
        let inner = kept(&root);
        let vfs = RestoredPathsVfs::new(&inner, root.clone(), deleted_files());
        let mut src = vfs.read_dir(&root.join("src")).unwrap();
        src.sort();
        assert_eq!(src, vec![root.join("src/gone"), root.join("src/kept.ts")]);
        let mut gone = vfs.read_dir(&root.join("src/gone")).unwrap();
        gone.sort();
        assert_eq!(
            gone,
            vec![root.join("src/gone/a.ts"), root.join("src/gone/deep")]
        );
        assert!(vfs
            .read_dir(&root)
            .unwrap()
            .contains(&root.join("top.json")));
    }

    #[test]
    fn a_listing_has_each_child_one_time() {
        let root = PathBuf::from("/repo");
        let mut inner = MemoryFs::new();
        inner.add(&root.join("src/gone/a.ts"), "export const a = 2;\n");
        let vfs = RestoredPathsVfs::new(&inner, root.clone(), deleted_files());
        let gone = vfs.read_dir(&root.join("src/gone")).unwrap();
        assert_eq!(gone.len(), 2, "{gone:?}");
    }
}
