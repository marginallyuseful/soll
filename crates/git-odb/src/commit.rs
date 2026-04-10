/// Commit object parser.
///
/// Git commit objects are text-based with a well-defined format:
/// ```text
/// tree <40-hex-oid>\n
/// parent <40-hex-oid>\n   (zero or more)
/// author ...\n
/// committer ...\n
/// \n
/// <commit message>
/// ```
///
/// This module extracts the tree OID and parent OIDs from the commit data,
/// which is all FileScope needs for tree diffing and merge-base computation.
use crate::util::hex_to_bytes;

/// Parsed commit metadata needed for tree diffing and merge-base.
///
/// Only the tree OID and parent OIDs are extracted; author, committer,
/// and message are ignored since FileScope doesn't need them.
#[derive(Debug, Clone)]
pub struct CommitInfo {
    /// The OID of the tree object this commit points to.
    pub tree_oid: [u8; 20],
    /// The OIDs of the parent commits (empty for root commits, one for
    /// normal commits, two or more for merges).
    pub parents: Vec<[u8; 20]>,
}

/// Parse a commit object's raw data into a [`CommitInfo`].
///
/// The `data` parameter should be the commit object's content *without* the
/// git header (i.e. what [`GitObject::data`] contains for a commit).
/// Returns `None` if the tree line is missing or OIDs are malformed.
pub fn parse_commit(data: &[u8]) -> Option<CommitInfo> {
    let text = std::str::from_utf8(data).ok()?;
    let mut tree_oid = None;
    let mut parents = Vec::new();

    for line in text.lines() {
        if line.is_empty() {
            // Blank line separates headers from message body.
            break;
        }
        if let Some(hex) = line.strip_prefix("tree ") {
            tree_oid = Some(hex_to_bytes(hex.trim())?);
        } else if let Some(hex) = line.strip_prefix("parent ") {
            parents.push(hex_to_bytes(hex.trim())?);
        }
    }

    Some(CommitInfo {
        tree_oid: tree_oid?,
        parents,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::bytes_to_hex;

    #[test]
    fn parse_root_commit() {
        let data = b"tree aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n\
                      author A <a@b> 1 +0000\n\
                      committer A <a@b> 1 +0000\n\
                      \n\
                      initial commit\n";

        let info = parse_commit(data).unwrap();
        assert_eq!(
            bytes_to_hex(&info.tree_oid),
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        );
        assert!(info.parents.is_empty());
    }

    #[test]
    fn parse_commit_with_parents() {
        let data = b"tree aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n\
                      parent bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n\
                      parent cccccccccccccccccccccccccccccccccccccccc\n\
                      author A <a@b> 1 +0000\n\
                      committer A <a@b> 1 +0000\n\
                      \n\
                      merge commit\n";

        let info = parse_commit(data).unwrap();
        assert_eq!(info.parents.len(), 2);
        assert_eq!(
            bytes_to_hex(&info.parents[0]),
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        );
    }
}
