/// Git ref resolution.
///
/// Refs are human-readable names (like `HEAD`, `refs/heads/main`) that point
/// to commit OIDs. They can be stored as:
/// - Loose refs: individual files under `.git/` (e.g. `.git/refs/heads/main`)
/// - Packed refs: a single `.git/packed-refs` file listing all refs
/// - Symbolic refs: files whose content starts with `ref: ` and point to
///   another ref (e.g. `.git/HEAD` -> `ref: refs/heads/main`)
///
/// This module resolves a ref name to its 20-byte OID by trying each
/// mechanism in order, following symbolic refs recursively.
use std::fs;
use std::path::Path;

use crate::util::hex_to_bytes;

/// Maximum depth for following symbolic refs to prevent infinite loops.
const MAX_SYMREF_DEPTH: usize = 10;

/// Resolve a ref name to a 20-byte OID.
///
/// Resolution order:
/// 1. Read `.git/HEAD` if refname is "HEAD", otherwise `.git/{refname}`
/// 2. If content starts with "ref: ", follow the symbolic ref recursively
/// 3. If content is a 40-char hex string, decode it as an OID
/// 4. Fall back to searching `.git/packed-refs`
///
/// Returns `None` if the ref cannot be resolved.
pub fn resolve_ref(git_dir: &Path, refname: &str) -> Option<[u8; 20]> {
    resolve_ref_depth(git_dir, refname, 0)
}

/// Inner recursive resolver with a depth guard.
fn resolve_ref_depth(git_dir: &Path, refname: &str, depth: usize) -> Option<[u8; 20]> {
    if depth > MAX_SYMREF_DEPTH {
        return None;
    }

    // Try reading the ref file directly.
    let ref_path = git_dir.join(refname);
    if let Ok(content) = fs::read_to_string(&ref_path) {
        let trimmed = content.trim();
        if let Some(target) = trimmed.strip_prefix("ref: ") {
            return resolve_ref_depth(git_dir, target, depth + 1);
        }
        if let Some(oid) = hex_to_bytes(trimmed) {
            return Some(oid);
        }
    }

    // Fall back to packed-refs.
    resolve_from_packed_refs(git_dir, refname)
}

/// Search the packed-refs file for a ref.
///
/// The packed-refs file format has one ref per line: `<40-hex-oid> <refname>`.
/// Lines starting with `#` are comments. Lines starting with `^` are peel
/// lines (for annotated tags) and are skipped.
fn resolve_from_packed_refs(git_dir: &Path, refname: &str) -> Option<[u8; 20]> {
    let packed_refs_path = git_dir.join("packed-refs");
    let content = fs::read_to_string(packed_refs_path).ok()?;

    for line in content.lines() {
        if line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        // Format: "<hex-oid> <refname>"
        if let Some((hex, name)) = line.split_once(' ') {
            if name == refname {
                return hex_to_bytes(hex);
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::bytes_to_hex;

    #[test]
    fn resolve_from_packed_refs_skips_comments() {
        let dir = tempfile::tempdir().unwrap();
        let git_dir = dir.path();

        let oid = [0xaa; 20];
        let hex = bytes_to_hex(&oid);
        let content =
            format!("# pack-refs with: peeled fully-peeled sorted\n{hex} refs/heads/main\n");
        fs::write(git_dir.join("packed-refs"), content).unwrap();

        let result = resolve_ref(git_dir, "refs/heads/main").unwrap();
        assert_eq!(result, oid);
    }

    #[test]
    fn resolve_symref() {
        let dir = tempfile::tempdir().unwrap();
        let git_dir = dir.path();

        // HEAD -> ref: refs/heads/main
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();

        // refs/heads/main -> oid
        let oid = [0xbb; 20];
        let hex = bytes_to_hex(&oid);
        let refs_dir = git_dir.join("refs").join("heads");
        fs::create_dir_all(&refs_dir).unwrap();
        fs::write(refs_dir.join("main"), format!("{hex}\n")).unwrap();

        let result = resolve_ref(git_dir, "HEAD").unwrap();
        assert_eq!(result, oid);
    }

    #[test]
    fn resolve_nonexistent_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(resolve_ref(dir.path(), "refs/heads/nope").is_none());
    }
}
