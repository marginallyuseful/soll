/// Unified git object database reader.
///
/// [`GitOdb`] provides the high-level API for reading git objects by OID,
/// resolving refs, diffing trees between commits, and computing merge-bases.
/// It tries loose objects first, then falls back to pack files.
///
/// This is the main entry point for consumers of this crate. It composes
/// all the lower-level modules (loose, pack, refs, commit, tree, merge_base)
/// into a single coherent interface.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::commit::parse_commit;
use crate::loose::{loose_oids_with_prefix, read_loose_object, read_loose_object_size};
use crate::merge_base::merge_base;
use crate::pack::{
    load_all_packs, pack_oids_with_prefix, read_object_from_packs, read_object_size_from_packs,
    CachedPack,
};
use crate::refs::resolve_ref;
use crate::rev::{resolve_rev, RevError};
use crate::tree::{diff_trees, parse_tree, TreeEntry};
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

    /// Return the decompressed data size of an object without reading its full data.
    ///
    /// For pack base objects the size is read directly from the varint header
    /// with **zero decompression**. For delta objects only the delta instruction
    /// stream is decompressed (much smaller than the final blob). Loose objects
    /// still require full decompression of the file but avoid copying the data
    /// portion.
    ///
    /// Use this instead of [`read_object`] when only the byte count is needed
    /// (e.g. to skip oversized files before committing to a full parse).
    pub fn read_object_size(&self, oid: &[u8; 20]) -> Option<u64> {
        if let Some(size) = read_loose_object_size(&self.objects_dir, oid) {
            return Some(size);
        }
        read_object_size_from_packs(&self.packs, oid)
    }

    /// Resolve a ref name (e.g. "HEAD", "refs/heads/main") to a 20-byte OID.
    ///
    /// Follows symbolic refs and searches packed-refs as fallback.
    pub fn resolve_ref(&self, refname: &str) -> Option<[u8; 20]> {
        resolve_ref(&self.git_dir, refname)
    }

    /// Resolve a revision such as `main~2^`, `HEAD^2` or `1a2b3c4d^` to an OID.
    ///
    /// The base is a ref name, a full SHA or an abbreviated SHA of at least
    /// four hex digits. It may be followed by any chain of `^`, `^N`, `~` and
    /// `~N`. The error reason names the part that failed.
    pub fn resolve_rev(&self, spec: &str) -> Result<[u8; 20], RevError> {
        resolve_rev(self, spec)
    }

    pub(crate) fn find_oids_by_prefix(&self, hex_prefix: &str) -> Vec<[u8; 20]> {
        let mut oids = loose_oids_with_prefix(&self.objects_dir, hex_prefix);
        oids.extend(pack_oids_with_prefix(&self.packs, hex_prefix));
        oids.sort_unstable();
        oids.dedup();
        oids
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

    /// Return the common git directory for this repository.
    ///
    /// For a normal (non-worktree) repository this is the `.git` directory
    /// itself. For a linked worktree, the worktree-private git dir contains a
    /// `commondir` file whose contents point back to the main `.git` directory.
    /// This method follows that indirection and returns the shared common dir.
    ///
    /// The returned path is always absolute.
    pub fn git_common_dir(&self) -> PathBuf {
        let commondir_file = self.git_dir.join("commondir");
        if commondir_file.exists() {
            if let Ok(content) = std::fs::read_to_string(&commondir_file) {
                let common_path = content.trim();
                let path = Path::new(common_path);
                if path.is_absolute() {
                    return path.to_path_buf();
                } else {
                    return self.git_dir.join(path);
                }
            }
        }
        self.git_dir.clone()
    }

    /// Walk the first-parent ancestry chain starting from `start`.
    ///
    /// Returns up to `max_depth` ancestor OIDs, NOT including `start` itself.
    /// Only the first parent is followed at each step (merge commits are treated
    /// as if they have a single parent). Stops early when a root commit is
    /// reached (no parents) or when `max_depth` ancestors have been collected.
    ///
    /// Unknown or unreadable commits silently terminate the walk.
    pub fn walk_ancestors(&self, start: &[u8; 20], max_depth: u32) -> Vec<[u8; 20]> {
        let mut ancestors = Vec::new();
        let mut current = *start;

        for _ in 0..max_depth {
            let obj = match self.read_object(&current) {
                Some(o) if o.kind == ObjectKind::Commit => o,
                _ => break,
            };
            let info = match parse_commit(&obj.data) {
                Some(i) => i,
                None => break,
            };
            // Root commit: no parents — stop.
            let first_parent = match info.parents.into_iter().next() {
                Some(p) => p,
                None => break,
            };
            ancestors.push(first_parent);
            current = first_parent;
        }

        ancestors
    }

    /// Return the root tree OID of a commit.
    ///
    /// Returns `None` if the object is missing or is not a commit.
    pub fn commit_tree_oid(&self, commit_oid: &[u8; 20]) -> Option<[u8; 20]> {
        let commit_obj = self.read_object(commit_oid)?;
        if commit_obj.kind != ObjectKind::Commit {
            return None;
        }
        Some(parse_commit(&commit_obj.data)?.tree_oid)
    }

    /// Read and parse a tree object into its entries.
    ///
    /// Returns `None` if the object is missing, is not a tree, or is malformed.
    pub fn read_tree(&self, tree_oid: &[u8; 20]) -> Option<Vec<TreeEntry>> {
        let tree_obj = self.read_object(tree_oid)?;
        if tree_obj.kind != ObjectKind::Tree {
            return None;
        }
        parse_tree(&tree_obj.data)
    }

    /// Collect every file path and its blob OID from the tree of a commit.
    ///
    /// Reads the given commit, resolves its root tree, and recursively walks
    /// all subtrees to build a flat map of `root-relative-path → blob OID`.
    /// Directory entries are not included in the map — only blobs (files).
    ///
    /// Returns `None` if the commit or its tree cannot be read or parsed.
    pub fn collect_tree_oids(&self, commit_oid: &[u8; 20]) -> Option<HashMap<String, [u8; 20]>> {
        let commit_obj = self.read_object(commit_oid)?;
        if commit_obj.kind != ObjectKind::Commit {
            return None;
        }
        let info = parse_commit(&commit_obj.data)?;

        let tree_obj = self.read_object(&info.tree_oid)?;
        if tree_obj.kind != ObjectKind::Tree {
            return None;
        }

        let mut map = HashMap::new();
        self.collect_tree_entries(&tree_obj.data, "", &mut map)?;
        Some(map)
    }

    /// Recursively collect file entries from a raw tree object into `map`.
    ///
    /// `prefix` is the slash-separated path accumulated by parent recursion
    /// levels. For each blob entry the final path is recorded in `map`; for
    /// tree entries the method recurses with the entry name appended to the
    /// prefix.
    ///
    /// Returns `None` if the tree data is malformed.
    fn collect_tree_entries(
        &self,
        tree_data: &[u8],
        prefix: &str,
        map: &mut HashMap<String, [u8; 20]>,
    ) -> Option<()> {
        let entries = parse_tree(tree_data)?;

        for entry in &entries {
            let name = String::from_utf8_lossy(&entry.name);
            let path = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };

            if entry.is_tree() {
                let subtree_obj = self.read_object(&entry.oid)?;
                if subtree_obj.kind == ObjectKind::Tree {
                    self.collect_tree_entries(&subtree_obj.data, &path, map)?;
                }
            } else {
                map.insert(path, entry.oid);
            }
        }

        Some(())
    }
}
