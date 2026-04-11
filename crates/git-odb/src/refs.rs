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
use std::path::{Path, PathBuf};

use crate::util::hex_to_bytes;

/// Maximum depth for following symbolic refs to prevent infinite loops.
const MAX_SYMREF_DEPTH: usize = 10;

/// Resolve a ref name to a 20-byte OID.
///
/// Resolution order:
/// 1. Read `git_dir/HEAD` if refname is "HEAD", otherwise `git_dir/{refname}`
/// 2. If content starts with "ref: ", follow the symbolic ref recursively
/// 3. If content is a 40-char hex string, decode it as an OID
/// 4. Fall back to searching `packed-refs`
///
/// For git worktrees, `git_dir` is the worktree's private dir (e.g.,
/// `.git/worktrees/<name>`) which contains `HEAD` but not branch refs.
/// Pass `common_dir` to also search the shared ref storage.
///
/// Returns `None` if the ref cannot be resolved.
pub fn resolve_ref(git_dir: &Path, refname: &str) -> Option<[u8; 20]> {
    let common_dir = read_common_dir(git_dir);
    resolve_ref_depth(git_dir, common_dir.as_deref(), refname, 0)
}

/// Reads the `commondir` file from a worktree's git dir.
///
/// Returns `Some(path)` when the file exists (worktree), `None` otherwise.
fn read_common_dir(git_dir: &Path) -> Option<PathBuf> {
    let common_file = git_dir.join("commondir");
    let content = fs::read_to_string(common_file).ok()?;
    let common_path = content.trim();
    let path = if Path::new(common_path).is_absolute() {
        PathBuf::from(common_path)
    } else {
        git_dir.join(common_path)
    };
    // Canonicalize to resolve ../.. patterns.
    path.canonicalize().ok()
}

/// Inner recursive resolver with a depth guard.
fn resolve_ref_depth(
    git_dir: &Path,
    common_dir: Option<&Path>,
    refname: &str,
    depth: usize,
) -> Option<[u8; 20]> {
    if depth > MAX_SYMREF_DEPTH {
        return None;
    }

    // Try reading the ref file from the worktree dir first.
    let ref_path = git_dir.join(refname);
    if let Ok(content) = fs::read_to_string(&ref_path) {
        let trimmed = content.trim();
        if let Some(target) = trimmed.strip_prefix("ref: ") {
            return resolve_ref_depth(git_dir, common_dir, target, depth + 1);
        }
        if let Some(oid) = hex_to_bytes(trimmed) {
            return Some(oid);
        }
    }

    // For worktrees: try the common dir for branch refs (refs/heads/*, etc.).
    if let Some(common) = common_dir {
        let common_ref_path = common.join(refname);
        if let Ok(content) = fs::read_to_string(&common_ref_path) {
            let trimmed = content.trim();
            if let Some(target) = trimmed.strip_prefix("ref: ") {
                return resolve_ref_depth(git_dir, Some(common), target, depth + 1);
            }
            if let Some(oid) = hex_to_bytes(trimmed) {
                return Some(oid);
            }
        }
        // Also try packed-refs in common dir.
        if let Some(oid) = resolve_from_packed_refs(common, refname) {
            return Some(oid);
        }
    }

    // Fall back to packed-refs in git_dir.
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
