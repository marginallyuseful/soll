//! Tree object parser and recursive tree diff.
//!
//! Git tree objects encode directory listings in a compact binary format:
//! repeated `"{mode} {name}\0{20-byte-raw-oid}"` entries. Entries are sorted
//! by name (git guarantees this), which enables an efficient merge-walk diff.
//!
//! The tree diff compares two trees recursively and returns only the file
//! paths that changed, skipping entire subtrees when their OIDs match.

/// A single entry in a git tree object.
///
/// Each entry has a mode (file permissions/type), a name, and the OID of
/// the child object (blob for files, tree for directories).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    /// The file mode as raw bytes (e.g. "100644", "40000").
    pub mode: Vec<u8>,
    /// The entry name (filename or directory name).
    pub name: Vec<u8>,
    /// The 20-byte SHA-1 OID of the child object.
    pub oid: [u8; 20],
}

impl TreeEntry {
    /// Returns true if this entry points to a subtree (directory).
    ///
    /// Tree entries have modes starting with '4' (typically "40000").
    /// Everything else (files, symlinks, submodules) is not a tree.
    pub fn is_tree(&self) -> bool {
        self.mode.first() == Some(&b'4')
    }

    pub fn is_symlink(&self) -> bool {
        self.mode == b"120000"
    }
}

/// Parse a tree object's raw data into a list of entries.
///
/// The `data` parameter should be the tree object's content *without* the
/// git header. Returns `None` if the data is malformed (truncated OID, etc).
pub fn parse_tree(data: &[u8]) -> Option<Vec<TreeEntry>> {
    let mut entries = Vec::new();
    let mut pos = 0;

    while pos < data.len() {
        // Find the space separating mode from name.
        let space_pos = data[pos..].iter().position(|&b| b == b' ')?;
        let mode = data[pos..pos + space_pos].to_vec();
        pos += space_pos + 1;

        // Find the null terminator after the name.
        let null_pos = data[pos..].iter().position(|&b| b == 0)?;
        let name = data[pos..pos + null_pos].to_vec();
        pos += null_pos + 1;

        // Read the 20-byte raw OID.
        if pos + 20 > data.len() {
            return None;
        }
        let mut oid = [0u8; 20];
        oid.copy_from_slice(&data[pos..pos + 20]);
        pos += 20;

        entries.push(TreeEntry { mode, name, oid });
    }

    Some(entries)
}

/// Recursively diff two trees and return the list of changed file paths.
///
/// Uses a merge-walk over the sorted entry lists. When two entries share the
/// same name and OID, the entire subtree is skipped. When they share the same
/// name but different OIDs and both are trees, we recurse. Otherwise the path
/// is recorded as changed.
///
/// `read_tree` is a callback that reads a tree object's raw data given its OID.
/// `prefix` is the path prefix for the current level of recursion.
///
/// Only file paths are returned, not directory paths.
pub fn diff_trees(
    tree_a: &[u8],
    tree_b: &[u8],
    prefix: &str,
    read_tree: &dyn Fn(&[u8; 20]) -> Option<Vec<u8>>,
) -> Option<Vec<String>> {
    let entries_a = parse_tree(tree_a)?;
    let entries_b = parse_tree(tree_b)?;

    let mut result = Vec::new();
    let mut i = 0;
    let mut j = 0;

    while i < entries_a.len() && j < entries_b.len() {
        let a = &entries_a[i];
        let b = &entries_b[j];

        match a.name.cmp(&b.name) {
            std::cmp::Ordering::Less => {
                // Entry only in tree A (deleted in B).
                collect_all_files(a, prefix, read_tree, &mut result);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                // Entry only in tree B (added in B).
                collect_all_files(b, prefix, read_tree, &mut result);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                if a.oid == b.oid {
                    // Same OID — skip entire subtree.
                } else if a.is_tree() && b.is_tree() {
                    // Both are trees with different OIDs — recurse.
                    let name_str = String::from_utf8_lossy(&a.name);
                    let child_prefix = if prefix.is_empty() {
                        name_str.to_string()
                    } else {
                        format!("{prefix}/{name_str}")
                    };
                    let data_a = read_tree(&a.oid)?;
                    let data_b = read_tree(&b.oid)?;
                    let mut child_paths = diff_trees(&data_a, &data_b, &child_prefix, read_tree)?;
                    result.append(&mut child_paths);
                } else {
                    // Different OIDs, at least one is not a tree — record as changed.
                    let name_str = String::from_utf8_lossy(&a.name);
                    let path = if prefix.is_empty() {
                        name_str.to_string()
                    } else {
                        format!("{prefix}/{name_str}")
                    };
                    result.push(path);
                }
                i += 1;
                j += 1;
            }
        }
    }

    // Remaining entries only in A (deleted).
    while i < entries_a.len() {
        collect_all_files(&entries_a[i], prefix, read_tree, &mut result);
        i += 1;
    }

    // Remaining entries only in B (added).
    while j < entries_b.len() {
        collect_all_files(&entries_b[j], prefix, read_tree, &mut result);
        j += 1;
    }

    Some(result)
}

/// Collect all file paths under a tree entry (recursively if it's a subtree).
///
/// Used when an entry exists in only one side of the diff, meaning everything
/// under it was added or removed.
fn collect_all_files(
    entry: &TreeEntry,
    prefix: &str,
    read_tree: &dyn Fn(&[u8; 20]) -> Option<Vec<u8>>,
    result: &mut Vec<String>,
) {
    let name_str = String::from_utf8_lossy(&entry.name);
    let path = if prefix.is_empty() {
        name_str.to_string()
    } else {
        format!("{prefix}/{name_str}")
    };

    if entry.is_tree() {
        if let Some(data) = read_tree(&entry.oid) {
            if let Some(children) = parse_tree(&data) {
                for child in &children {
                    collect_all_files(child, &path, read_tree, result);
                }
            }
        }
    } else {
        result.push(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal tree object from entries.
    fn build_tree(entries: &[(&[u8], &str, [u8; 20])]) -> Vec<u8> {
        let mut data = Vec::new();
        for (mode, name, oid) in entries {
            data.extend_from_slice(mode);
            data.push(b' ');
            data.extend_from_slice(name.as_bytes());
            data.push(0);
            data.extend_from_slice(oid);
        }
        data
    }

    #[test]
    fn parse_tree_single_entry() {
        let oid = [0xaa; 20];
        let data = build_tree(&[(b"100644", "hello.txt", oid)]);
        let entries = parse_tree(&data).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, b"hello.txt");
        assert_eq!(entries[0].oid, oid);
        assert!(!entries[0].is_tree());
    }

    #[test]
    fn parse_tree_dir_entry() {
        let oid = [0xbb; 20];
        let data = build_tree(&[(b"40000", "src", oid)]);
        let entries = parse_tree(&data).unwrap();
        assert!(entries[0].is_tree());
    }

    #[test]
    fn diff_identical_trees() {
        let oid = [0xaa; 20];
        let data = build_tree(&[(b"100644", "file.txt", oid)]);
        let paths = diff_trees(&data, &data, "", &|_| None).unwrap();
        assert!(paths.is_empty());
    }

    #[test]
    fn diff_added_file() {
        let oid_a = [0xaa; 20];
        let oid_b = [0xbb; 20];
        let tree_a = build_tree(&[(b"100644", "a.txt", oid_a)]);
        let tree_b = build_tree(&[(b"100644", "a.txt", oid_a), (b"100644", "b.txt", oid_b)]);
        let paths = diff_trees(&tree_a, &tree_b, "", &|_| None).unwrap();
        assert_eq!(paths, vec!["b.txt"]);
    }

    #[test]
    fn diff_changed_file() {
        let oid_a = [0xaa; 20];
        let oid_b = [0xbb; 20];
        let tree_a = build_tree(&[(b"100644", "file.txt", oid_a)]);
        let tree_b = build_tree(&[(b"100644", "file.txt", oid_b)]);
        let paths = diff_trees(&tree_a, &tree_b, "", &|_| None).unwrap();
        assert_eq!(paths, vec!["file.txt"]);
    }
}
