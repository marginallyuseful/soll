/// The kind of a git object (commit, tree, blob, or tag).
///
/// Git stores four fundamental object types. This enum represents them
/// so callers can dispatch on the kind without string-matching headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    /// A commit object recording a tree OID, parent OIDs, author, and message.
    Commit,
    /// A tree object listing directory entries (mode, name, child OID).
    Tree,
    /// A blob object containing raw file content.
    Blob,
    /// A tag object pointing to another object with optional metadata.
    Tag,
}

/// A git object consisting of its kind and raw data bytes.
///
/// The `data` field contains the object's content *without* the git header
/// (`"{type} {size}\0"`). This matches what `git cat-file -p` shows for
/// blobs and what parsers in `commit.rs` / `tree.rs` expect.
#[derive(Debug, Clone)]
pub struct GitObject {
    /// What type of git object this is.
    pub kind: ObjectKind,
    /// The raw object data, excluding the header.
    pub data: Vec<u8>,
}
