//! Spike: git-object-store-shaped content-addressed cache.
//!
//! Throwaway prototype — not part of the soll workspace. Goal is to validate:
//!   1. multi-process concurrent reads + writes without exclusive lock,
//!   2. idempotent writes via content-addressed naming + atomic rename,
//!   3. how much of `gix-*` cleanly composes for our use case.

pub mod segment;
pub mod compactor;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 8-byte content hash; xxhash3-64 in real use. Kept as `[u8; 8]` to mirror
/// the shape of `crates/store/src/types.rs::CachedFileFact::content_hash`.
pub type Key = [u8; 8];

/// Marker trait so callers can later abstract over backends (loose, packed,
/// composed). Methods live on the impls until we have >1 backend.
pub trait BlobStore: Send + Sync {}

/// Loose blob store: one file per blob, sharded by first hex byte.
///
/// Layout: `<root>/<aa>/<full-hex>` — same shape as `.git/objects/`.
/// Writes go through a tempfile in the same directory + atomic `persist()`
/// (which uses `link()` then falls back to `rename()`).
pub struct LooseStore {
    root: PathBuf,
}

impl LooseStore {
    /// Open or create a store rooted at `dir`.
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self { root: dir.to_path_buf() })
    }

    fn path_for(&self, key: &Key) -> PathBuf {
        let hex = bytes_to_hex(key);
        let (prefix, _) = hex.split_at(2);
        self.root.join(prefix).join(&hex)
    }

    /// Write a blob. Atomic via tempfile + rename.
    pub fn put(&self, key: &Key, payload: &[u8]) -> io::Result<()> {
        let final_path = self.path_for(key);
        let parent = final_path.parent().expect("path_for always has parent");
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        use std::io::Write as _;
        tmp.write_all(payload)?;
        tmp.flush()?;
        tmp.persist(&final_path).map_err(|e| e.error)?;
        Ok(())
    }

    /// Read a blob by key. `None` if absent.
    pub fn get(&self, key: &Key) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.path_for(key)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Cheap membership test — single `stat()`, avoids reading payload.
    pub fn contains(&self, key: &Key) -> io::Result<bool> {
        match fs::metadata(self.path_for(key)) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Delete a blob. Idempotent.
    pub fn delete(&self, key: &Key) -> io::Result<()> {
        match fs::remove_file(self.path_for(key)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Walk every shard and yield each present key. Allocates a Vec then turns
    /// it into an iterator — fine for a spike, fine for our scale.
    pub fn iter_keys(&self) -> io::Result<impl Iterator<Item = Key>> {
        let mut out = Vec::new();
        // root may not yet have shards if nothing was written.
        if !self.root.exists() {
            return Ok(out.into_iter());
        }
        for shard in fs::read_dir(&self.root)? {
            let shard = shard?;
            if !shard.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(shard.path())? {
                let entry = entry?;
                let name = entry.file_name();
                let s = match name.to_str() {
                    Some(s) => s,
                    None => continue,
                };
                if s.len() != 16 {
                    continue;
                }
                if let Some(k) = hex_to_bytes(s) {
                    out.push(k);
                }
            }
        }
        Ok(out.into_iter())
    }
}

impl BlobStore for LooseStore {}

fn bytes_to_hex(b: &Key) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(16);
    for byte in b {
        let _ = write!(s, "{byte:02x}");
    }
    s
}

fn hex_to_bytes(s: &str) -> Option<Key> {
    if s.len() != 16 {
        return None;
    }
    let mut out = [0u8; 8];
    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
        let hi = char::from(chunk[0]).to_digit(16)?;
        let lo = char::from(chunk[1]).to_digit(16)?;
        out[i] = (hi * 16 + lo) as u8;
    }
    Some(out)
}

pub use segment::SegmentStore;
