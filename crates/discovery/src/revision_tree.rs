//! Read access to the files of one git revision.

use std::path::Path;

use soll_git_odb::{GitOdb, ObjectKind};

/// The tree of one revision, read from the object database.
///
/// [`RevisionTree::blob`] walks the trees from the root for one path and
/// reads nothing else, so the cost follows the number of paths asked for and
/// not the size of the repository.
pub struct RevisionTree {
    odb: GitOdb,
    root_tree: [u8; 20],
}

impl RevisionTree {
    /// Opens the tree of `rev` in the repository at `root`.
    ///
    /// `rev` is anything that [`GitOdb::resolve_rev`] accepts. Returns `None`
    /// when the repository cannot be opened or `rev` has no commit tree.
    pub fn open(root: &Path, rev: &str) -> Option<Self> {
        let odb = GitOdb::open(root)?;
        let commit = odb.resolve_rev(rev).ok()?;
        let root_tree = odb.commit_tree_oid(&commit)?;
        Some(Self { odb, root_tree })
    }

    /// Returns the content of the file at the root-relative `path`.
    ///
    /// Returns `None` when the revision has no file at `path`, when `path`
    /// names a directory, or when the object cannot be read.
    pub fn blob(&self, path: &str) -> Option<Vec<u8>> {
        let mut tree = self.root_tree;
        let mut names = path.split('/').peekable();
        while let Some(name) = names.next() {
            let entries = self.odb.read_tree(&tree)?;
            let entry = entries.iter().find(|e| e.name == name.as_bytes())?;
            if names.peek().is_some() {
                if !entry.is_tree() {
                    return None;
                }
                tree = entry.oid;
            } else {
                if entry.is_tree() {
                    return None;
                }
                let object = self.odb.read_object(&entry.oid)?;
                return (object.kind == ObjectKind::Blob).then_some(object.data);
            }
        }
        None
    }
}
