/// Unified git object database reader.
///
/// [`GitOdb`] provides the high-level API for reading git objects by OID,
/// resolving refs, diffing trees between commits, and computing merge-bases.
/// It tries loose objects first, then falls back to pack files.
///
/// This is the main entry point for consumers of this crate. It composes
/// all the lower-level modules (loose, pack, refs, commit, tree, merge_base)
/// into a single coherent interface.
use std::path::{Path, PathBuf};

use crate::commit::parse_commit;
use crate::loose::read_loose_object;
use crate::merge_base::merge_base;
use crate::pack::{load_all_packs, read_object_from_packs, CachedPack};
use crate::refs::resolve_ref;
use crate::tree::diff_trees;
use crate::types::{GitObject, ObjectKind};

/// A read-only handle to a git repository's object database.
///
/// Created via [`GitOdb::open`], which locates the `.git` directory (handling
/// both normal repos and worktrees). All reads go through [`read_object`](Self::read_object)
/// which tries loose objects first, then pack files.
pub struct GitOdb {
    /// Path to the `.git` directory (or the real git dir for worktrees).
    git_dir: PathBuf,
    /// Path to `.git/objects`.
    objects_dir: PathBuf,
    /// Pre-loaded pack indices and memory-mapped pack data. Populated once
    /// during [`open`](Self::open) so that subsequent object lookups avoid
    /// re-reading `.idx` and `.pack` files from disk.
    packs: Vec<CachedPack>,
}

impl GitOdb {
    /// Open a git repository's object database.
    ///
    /// `root` should be the repository root (containing `.git`). Handles both
    /// normal repos (where `.git` is a directory) and worktrees (where `.git`
    /// is a file containing `gitdir: <path>`).
    ///
    /// Returns `None` if `.git` doesn't exist or is malformed.
    pub fn open(root: &Path) -> Option<Self> {
        let dot_git = root.join(".git");

        let git_dir = if dot_git.is_dir() {
            dot_git
        } else if dot_git.is_file() {
            // Worktree: .git is a file with "gitdir: <path>"
            let content = std::fs::read_to_string(&dot_git).ok()?;
            let gitdir_path = content.strip_prefix("gitdir: ")?.trim();
            let path = Path::new(gitdir_path);
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                root.join(path)
            }
        } else {
            return None;
        };

        // For worktrees, the objects dir is in the *common* git dir.
        // A worktree's git dir contains a `commondir` file pointing to
        // the shared directory. If it doesn't exist, use git_dir directly.
        let common_dir = git_dir.join("commondir");
        let objects_dir = if common_dir.exists() {
            let content = std::fs::read_to_string(&common_dir).ok()?;
            let common_path = content.trim();
            let common = if Path::new(common_path).is_absolute() {
                PathBuf::from(common_path)
            } else {
                git_dir.join(common_path)
            };
            common.join("objects")
        } else {
            git_dir.join("objects")
        };

        let packs = load_all_packs(&objects_dir);

        Some(GitOdb {
            git_dir,
            objects_dir,
            packs,
        })
    }

    /// Read a git object by its 20-byte OID.
    ///
    /// Tries the loose object store first (individual zlib files), then
    /// searches pack files. Returns `None` if the object is not found.
    pub fn read_object(&self, oid: &[u8; 20]) -> Option<GitObject> {
        // Try loose first.
        if let Some(obj) = read_loose_object(&self.objects_dir, oid) {
            return Some(obj);
        }

        // Fall back to cached packs (indices loaded + data mmap'd at open time).
        read_object_from_packs(&self.packs, oid)
    }

    /// Resolve a ref name (e.g. "HEAD", "refs/heads/main") to a 20-byte OID.
    ///
    /// Follows symbolic refs and searches packed-refs as fallback.
    pub fn resolve_ref(&self, refname: &str) -> Option<[u8; 20]> {
        resolve_ref(&self.git_dir, refname)
    }

    /// Compute the file paths that changed between two commits.
    ///
    /// Parses both commits to get their tree OIDs, then recursively diffs
    /// the trees. Returns only file paths (not directory paths), with
    /// forward-slash separators.
    ///
    /// Returns `None` if either commit cannot be read or parsed, or if
    /// tree data is malformed.
    pub fn diff_tree_paths(
        &self,
        base_commit: &[u8; 20],
        head_commit: &[u8; 20],
    ) -> Option<Vec<String>> {
        let base_obj = self.read_object(base_commit)?;
        let head_obj = self.read_object(head_commit)?;

        if base_obj.kind != ObjectKind::Commit || head_obj.kind != ObjectKind::Commit {
            return None;
        }

        let base_info = parse_commit(&base_obj.data)?;
        let head_info = parse_commit(&head_obj.data)?;

        let base_tree_obj = self.read_object(&base_info.tree_oid)?;
        let head_tree_obj = self.read_object(&head_info.tree_oid)?;

        if base_tree_obj.kind != ObjectKind::Tree || head_tree_obj.kind != ObjectKind::Tree {
            return None;
        }

        diff_trees(&base_tree_obj.data, &head_tree_obj.data, "", &|oid| {
            let obj = self.read_object(oid)?;
            if obj.kind == ObjectKind::Tree {
                Some(obj.data)
            } else {
                None
            }
        })
    }

    /// Find the merge-base (most recent common ancestor) of two commits.
    ///
    /// Uses two-frontier BFS, reading parent OIDs from commit objects.
    /// Returns `None` if the two commits have no common ancestor.
    pub fn merge_base(&self, a: &[u8; 20], b: &[u8; 20]) -> Option<[u8; 20]> {
        merge_base(a, b, &|oid| {
            let obj = self.read_object(oid)?;
            if obj.kind != ObjectKind::Commit {
                return None;
            }
            let info = parse_commit(&obj.data)?;
            Some(info.parents)
        })
    }
}
