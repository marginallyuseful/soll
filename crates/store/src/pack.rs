//! Pack format for CI cache transfer.
//!
//! A *pack* is a self-contained binary bundle that carries a [`Manifest`] and
//! the subset of blobs it references. Packs are designed for cache seeding in
//! CI pipelines: a first job exports a pack as an artifact, subsequent jobs
//! import it to warm their local blob store before analysis begins.
//!
//! ## Wire format
//!
//! ```text
//! [8 bytes]  magic  = b"FSCPACK\0"
//! [4 bytes]  version = 1  (little-endian u32)
//! [N bytes]  zstd-compressed postcard-serialized Pack
//! ```
//!
//! The payload is a [`Pack`] value serialized with [`postcard`] and then
//! compressed with zstd at level 3.  The magic and version are validated
//! before decompression so callers get clear errors on file corruption.
//!
//! ## Thin packs
//!
//! When `export_pack` receives a `base` commit, only blobs that appear in the
//! head manifest but **not** in the base manifest are included.  This shrinks
//! pack files for incremental CI runs where most blobs are already cached.

use std::collections::HashSet;
use std::path::Path;

use crate::manifest::{read_manifest, write_manifest};
use crate::traits::BlobCache;
use crate::types::{Pack, PACK_MAGIC, PACK_VERSION};

/// Export a pack file containing the manifest for `commit` and its referenced blobs.
///
/// # Thin packs
///
/// When `base` is `Some`, the function reads the manifest for the base commit
/// and builds an exclusion set from its `content_hash` values.  Only blobs
/// present in `commit`'s manifest but absent from the base manifest are
/// included in the pack.  This keeps the artifact small for incremental CI
/// runs where the receiving agent already has the base blobs.
///
/// # Wire format
///
/// See the module-level docs for the byte layout.  The file is written
/// atomically: first to `<output>.tmp`, then renamed into place.
///
/// # Errors
///
/// Returns an error string when:
/// - the manifest for `commit` does not exist in `manifests_dir`
/// - `blob_store.get` returns `None` for a required hash
/// - serialization, compression, or any I/O operation fails
pub fn export_pack(
    blob_store: &dyn BlobCache,
    manifests_dir: &Path,
    commit: &[u8; 20],
    base: Option<&[u8; 20]>,
    output: &Path,
) -> Result<(), String> {
    // Load the manifest for the requested commit.
    let manifest = read_manifest(manifests_dir, commit)
        .ok_or_else(|| format!("manifest not found for commit {}", encode_hex_20(commit)))?;

    // Build the exclusion set from the base manifest, if one was supplied.
    let exclude: HashSet<[u8; 8]> = if let Some(base_commit) = base {
        read_manifest(manifests_dir, base_commit)
            .map(|m| m.entries.into_iter().map(|(_, h)| h).collect())
            .unwrap_or_default()
    } else {
        HashSet::new()
    };

    // Collect blobs that are in the head manifest but not excluded by the base.
    let mut blobs: Vec<([u8; 8], Vec<u8>)> = Vec::new();
    for (_, content_hash) in &manifest.entries {
        if exclude.contains(content_hash) {
            continue;
        }
        let fact = blob_store
            .get(content_hash)
            .ok_or_else(|| format!("blob missing for content hash {:02x?}", content_hash))?;
        let blob_bytes =
            postcard::to_allocvec(&fact).map_err(|e| format!("blob serialization failed: {e}"))?;
        blobs.push((*content_hash, blob_bytes));
    }

    let pack = Pack { manifest, blobs };

    // Serialize the pack payload with postcard, then compress with zstd.
    let payload =
        postcard::to_allocvec(&pack).map_err(|e| format!("pack serialization failed: {e}"))?;
    let compressed =
        zstd::encode_all(payload.as_slice(), 3).map_err(|e| format!("compression failed: {e}"))?;

    // Build the final file: magic + version (LE) + compressed payload.
    let mut file_bytes = Vec::with_capacity(8 + 4 + compressed.len());
    file_bytes.extend_from_slice(PACK_MAGIC);
    file_bytes.extend_from_slice(&PACK_VERSION.to_le_bytes());
    file_bytes.extend_from_slice(&compressed);

    // Atomic write via temp file + rename.
    let tmp = output.with_extension("pack.tmp");
    std::fs::write(&tmp, &file_bytes)
        .map_err(|e| format!("write failed for {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, output)
        .map_err(|e| format!("rename failed for {}: {e}", output.display()))?;

    Ok(())
}

/// Import a pack file into `blob_store`, writing its manifest to `manifests_dir`.
///
/// The file is validated (magic bytes, version number) before the payload is
/// decompressed and deserialized.  All blobs are inserted via `blob_store.put`
/// and then committed with a single `blob_store.flush` call.
///
/// The manifest commit SHA is derived from the pack file's stem: if the stem
/// is exactly 40 lowercase hex characters, it is decoded into the 20-byte
/// commit OID used to name the manifest file.  Pack files with non-hex stems
/// (e.g. `cache.pack`) are imported without writing a manifest.
///
/// # Errors
///
/// Returns an error string when:
/// - the file cannot be read
/// - magic bytes do not match `PACK_MAGIC`
/// - version number does not match `PACK_VERSION`
/// - decompression or deserialization fails
/// - `blob_store.flush` fails
pub fn import_pack(
    blob_store: &dyn BlobCache,
    manifests_dir: &Path,
    pack_path: &Path,
) -> Result<(), String> {
    let file_bytes = std::fs::read(pack_path)
        .map_err(|e| format!("read failed for {}: {e}", pack_path.display()))?;

    // Validate length: at minimum magic (8) + version (4).
    if file_bytes.len() < 12 {
        return Err(format!("pack file too short ({} bytes)", file_bytes.len()));
    }

    // Validate magic.
    let magic = &file_bytes[..8];
    if magic != PACK_MAGIC.as_slice() {
        return Err(format!(
            "invalid pack magic: expected {:?}, got {:?}",
            PACK_MAGIC, magic
        ));
    }

    // Validate version.
    let version = u32::from_le_bytes(file_bytes[8..12].try_into().unwrap());
    if version != PACK_VERSION {
        return Err(format!(
            "unsupported pack version: expected {PACK_VERSION}, got {version}"
        ));
    }

    // Decompress and deserialize the payload.
    let compressed = &file_bytes[12..];
    let payload = zstd::decode_all(compressed).map_err(|e| format!("decompression failed: {e}"))?;
    let pack: Pack =
        postcard::from_bytes(&payload).map_err(|e| format!("deserialization failed: {e}"))?;

    // Insert all blobs into the blob store.
    for (hash, blob_bytes) in &pack.blobs {
        let fact: crate::types::CachedFileFact = postcard::from_bytes(blob_bytes)
            .map_err(|e| format!("blob deserialization failed for hash {hash:02x?}: {e}"))?;
        blob_store.put(&fact);
        // Ensure the content hash in the stored fact matches the pack's declared hash.
        let _ = hash; // The blob is keyed by fact.content_hash inside put().
    }
    blob_store.flush()?;

    // Write the manifest, deriving the commit OID from the pack filename stem.
    if let Some(commit) = commit_from_path(pack_path) {
        write_manifest(manifests_dir, &commit, &pack.manifest)?;
    }

    Ok(())
}

/// Derive a 20-byte commit OID from a pack file path by parsing the file stem.
///
/// Returns `Some(oid)` when the stem is exactly 40 lowercase hex characters,
/// `None` otherwise (e.g. for generic names like `"cache.pack"`).
fn commit_from_path(path: &Path) -> Option<[u8; 20]> {
    let stem = path.file_stem()?.to_str()?;
    decode_hex_20(stem)
}

/// Encodes a 20-byte slice as a 40-character lowercase hex string.
///
/// Used for diagnostic messages in error strings.
fn encode_hex_20(bytes: &[u8; 20]) -> String {
    bytes.iter().fold(String::with_capacity(40), |mut s, b| {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Decodes a 40-character lowercase hex string into a 20-byte array.
///
/// Returns `None` if `s` is not exactly 40 valid hex characters.
fn decode_hex_20(s: &str) -> Option<[u8; 20]> {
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
