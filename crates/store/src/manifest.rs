//! Filesystem operations for per-commit manifests.
//!
//! A manifest maps every discovered source file to its cached content hash for
//! a specific git commit. This module handles reading, writing, listing, and
//! deleting manifest files on disk.
//!
//! Each manifest is serialized with [`postcard`], compressed with zstd at level 1,
//! and written atomically via a temp-file rename. Files are named after the
//! commit OID in lowercase hex: `<40-hex-sha>.manifest`.

use std::path::Path;

use crate::types::Manifest;

/// Encodes a 20-byte commit OID as a 40-character lowercase hex string.
///
/// Used to derive the filename for a manifest on disk.
fn encode_hex(bytes: &[u8; 20]) -> String {
    bytes.iter().fold(String::with_capacity(40), |mut s, b| {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Decodes a 40-character lowercase hex string into a 20-byte commit OID.
///
/// Returns `None` if the string is not exactly 40 valid hex characters.
fn decode_hex(s: &str) -> Option<[u8; 20]> {
    if s.len() != 40 {
        return None;
    }
    let mut out = [0u8; 20];
    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
        let hi = char::from(chunk[0]).to_digit(16)?;
        let lo = char::from(chunk[1]).to_digit(16)?;
        out[i] = (hi * 16 + lo) as u8;
    }
    Some(out)
}

/// Writes a manifest to `manifests_dir` for the given `commit`.
///
/// The manifest is serialized with postcard, compressed with zstd at level 1,
/// and written atomically: first to a `.tmp` file alongside the final path,
/// then renamed into place to prevent torn reads.
///
/// # Errors
///
/// Returns an error string if serialization, compression, or any I/O operation fails.
pub fn write_manifest(
    manifests_dir: &Path,
    commit: &[u8; 20],
    manifest: &Manifest,
) -> Result<(), String> {
    let hex = encode_hex(commit);
    let final_path = manifests_dir.join(format!("{hex}.manifest"));
    let tmp_path = manifests_dir.join(format!("{hex}.manifest.tmp"));

    let postcard_bytes =
        postcard::to_allocvec(manifest).map_err(|e| format!("serialization failed: {e}"))?;
    let compressed = zstd::encode_all(postcard_bytes.as_slice(), 1)
        .map_err(|e| format!("compression failed: {e}"))?;

    std::fs::write(&tmp_path, &compressed)
        .map_err(|e| format!("write failed for {}: {e}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, &final_path)
        .map_err(|e| format!("rename failed for {}: {e}", final_path.display()))?;

    Ok(())
}

/// Reads and deserializes a manifest from `manifests_dir` for the given `commit`.
///
/// Returns `None` when the manifest file does not exist or cannot be decoded
/// (e.g. corrupted, truncated, or written by an incompatible schema version).
/// Callers should treat `None` as a cache miss and rebuild the manifest.
pub fn read_manifest(manifests_dir: &Path, commit: &[u8; 20]) -> Option<Manifest> {
    let hex = encode_hex(commit);
    let path = manifests_dir.join(format!("{hex}.manifest"));

    let compressed = std::fs::read(&path).ok()?;
    let decompressed = zstd::decode_all(compressed.as_slice()).ok()?;
    postcard::from_bytes::<Manifest>(&decompressed).ok()
}

/// Lists all commit OIDs for which a manifest exists in `manifests_dir`.
///
/// Scans the directory for files matching `<40-hex>.manifest` and parses the
/// hex stem back into a 20-byte OID. Files with non-matching names are silently
/// skipped, so temp files or unrelated files do not cause errors.
///
/// # Errors
///
/// Returns an error string if the directory cannot be read.
pub fn list_manifests(manifests_dir: &Path) -> Result<Vec<[u8; 20]>, String> {
    let entries = std::fs::read_dir(manifests_dir)
        .map_err(|e| format!("read_dir failed for {}: {e}", manifests_dir.display()))?;

    let mut commits = Vec::new();
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("directory entry error in {}: {e}", manifests_dir.display()))?;
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if let Some(stem) = name.strip_suffix(".manifest") {
            if let Some(oid) = decode_hex(stem) {
                commits.push(oid);
            }
        }
    }

    Ok(commits)
}

/// Deletes the manifest file for `commit` from `manifests_dir`.
///
/// Returns `Ok(true)` when the file was found and deleted, `Ok(false)` when the
/// file did not exist (idempotent delete). Returns an error only for unexpected
/// I/O failures such as permission errors.
pub fn delete_manifest(manifests_dir: &Path, commit: &[u8; 20]) -> Result<bool, String> {
    let hex = encode_hex(commit);
    let path = manifests_dir.join(format!("{hex}.manifest"));

    match std::fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("delete failed for {}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_hex_round_trip() {
        let commit = [0xAB; 20];
        let hex = encode_hex(&commit);
        assert_eq!(hex.len(), 40);
        assert_eq!(decode_hex(&hex), Some(commit));
    }

    #[test]
    fn decode_hex_rejects_short_input() {
        assert_eq!(decode_hex("ab"), None);
    }

    #[test]
    fn decode_hex_rejects_invalid_chars() {
        let bad = "zz".repeat(20);
        assert_eq!(decode_hex(&bad), None);
    }
}
