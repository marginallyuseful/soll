//! Read access to the files of one git revision.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use soll_git_odb::{GitOdb, ObjectKind};

type Entries = HashMap<Vec<u8>, ([u8; 20], Vec<u8>)>;

/// The tree of one revision, read from the object database.
///
/// [`RevisionTree::blob`] walks the trees from the root for one path and
/// reads nothing else, so the cost follows the number of paths asked for and
/// not the size of the repository. Each tree is read and indexed one time.
pub struct RevisionTree {
    odb: GitOdb,
    root_tree: [u8; 20],
    trees: RefCell<HashMap<[u8; 20], Option<Rc<Entries>>>>,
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
        Some(Self {
            odb,
            root_tree,
            trees: RefCell::new(HashMap::new()),
        })
    }

    fn entries(&self, oid: &[u8; 20]) -> Option<Rc<Entries>> {
        if let Some(known) = self.trees.borrow().get(oid) {
            return known.clone();
        }
        let read = self.odb.read_tree(oid).map(|entries| {
            Rc::new(
                entries
                    .into_iter()
                    .map(|entry| (entry.name, (entry.oid, entry.mode)))
                    .collect::<Entries>(),
            )
        });
        self.trees.borrow_mut().insert(*oid, read.clone());
        read
    }

    fn file_entry(&self, path: &str) -> Option<[u8; 20]> {
        let mut tree = self.root_tree;
        let mut names = path.split('/').peekable();
        while let Some(name) = names.next() {
            let entries = self.entries(&tree)?;
            let (oid, mode) = entries.get(name.as_bytes())?;
            let is_tree = mode.first() == Some(&b'4');
            if names.peek().is_some() {
                if !is_tree {
                    return None;
                }
                tree = *oid;
            } else {
                return (!is_tree && mode.as_slice() != b"160000").then_some(*oid);
            }
        }
        None
    }

    /// Tells whether the revision has a file at the root-relative `path`.
    ///
    /// Reads trees only. It does not read the blob.
    pub fn has_file(&self, path: &str) -> bool {
        self.file_entry(path).is_some()
    }

    /// Returns the content of the file at the root-relative `path`.
    ///
    /// Returns `None` when the revision has no file at `path`, when `path`
    /// names a directory, or when the object cannot be read.
    pub fn blob(&self, path: &str) -> Option<Vec<u8>> {
        let oid = self.file_entry(path)?;
        let object = self.odb.read_object(&oid)?;
        (object.kind == ObjectKind::Blob).then_some(object.data)
    }
}
