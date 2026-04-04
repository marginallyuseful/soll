//! Flat-file implementation of `FactsCache` backed by a single postcard-serialized file.
//!
//! `FlatFileCache` loads the entire cache into a `HashMap` at open time and
//! writes it back atomically on flush. This avoids the overhead of a database
//! engine (redb, SQLite) while still providing content-addressed lookups and
//! schema-version invalidation.
//!
//! The on-disk format is:
//! ```text
//! [8 bytes: magic b"FSCACHE\0"]
//! [4 bytes: format version u32 LE]
//! [rest:    postcard-serialized CacheFile struct]
//! ```

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use crate::traits::FactsCache;
use crate::types::{
    CacheFile, CacheFileEntry, CachedFileFact, CACHE_FILE_MAGIC, CACHE_FILE_VERSION,
};

/// In-memory representation of a single cache entry.
///
/// Stores the 8-byte content hash alongside the postcard-serialized fact blob
/// so that `get_by_content` can reject stale entries without deserializing.
struct CacheEntry {
    /// 8-byte content hash for fast rejection in `get_by_content`.
    hash: [u8; 8],
    /// Postcard-serialized `CachedFileFact` bytes.
    data: Vec<u8>,
}

/// A flat-file facts cache that loads everything into memory on open and
/// writes back atomically on flush.
///
/// All entries live in a `HashMap` behind a `RwLock`, giving concurrent
/// read access from multiple threads. Writes are buffered in a `pending`
/// vector and merged into the map during `flush`.
///
/// # File format
///
/// The cache file starts with an 8-byte magic (`b"FSCACHE\0"`) followed by
/// a 4-byte little-endian format version. The remainder is a
/// postcard-serialized [`CacheFile`] struct containing the schema version,
/// the stored git revision, and all entries.
///
/// # Usage
///
/// ```no_run
/// use filescope_store::flat_file::FlatFileCache;
///
/// let cache = FlatFileCache::open(
///     std::path::Path::new("/tmp/cache.bin"),
///     "1",
/// ).expect("failed to open cache");
/// ```
pub struct FlatFileCache {
    /// Path to the cache file on disk.
    file_path: PathBuf,
    /// In-memory entries, keyed by workspace-relative path.
    entries: RwLock<HashMap<String, CacheEntry>>,
    /// Buffered writes waiting for the next `flush`.
    pending: Mutex<Vec<CachedFileFact>>,
    /// Schema version string used for invalidation.
    schema_version: String,
    /// Stored git revision from the last flush.
    revision: RwLock<Option<String>>,
}

impl FlatFileCache {
    /// Open or create a flat-file cache at the given path.
    ///
    /// On open this method:
    /// 1. Creates the parent directory if it does not exist.
    /// 2. Reads the file (if it exists), validates the magic and version header.
    /// 3. Deserializes the `CacheFile` from the remaining bytes via postcard.
    /// 4. If the stored `schema_version` differs from the provided one, the
    ///    cache is treated as empty.
    /// 5. If the file is missing, corrupted, or has wrong magic/version, the
    ///    cache starts empty.
    ///
    /// Returns an error string only if the parent directory cannot be created.
    pub fn open(file_path: &Path, schema_version: &str) -> Result<Self, String> {
        // Ensure parent directory exists.
        if let Some(parent) = file_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create parent directory: {e}"))?;
        }

        let mut entries = HashMap::new();
        let mut revision = None;

        if let Ok(raw) = std::fs::read(file_path) {
            if let Some(cache_file) = Self::decode_file(&raw, schema_version) {
                revision = cache_file.head_rev;
                for entry in cache_file.entries {
                    entries.insert(
                        entry.path,
                        CacheEntry {
                            hash: entry.hash,
                            data: entry.data,
                        },
                    );
                }
            }
        }

        Ok(Self {
            file_path: file_path.to_path_buf(),
            entries: RwLock::new(entries),
            pending: Mutex::new(Vec::new()),
            schema_version: schema_version.to_string(),
            revision: RwLock::new(revision),
        })
    }

    /// Decode a raw file into a `CacheFile`, validating magic, version, and schema.
    ///
    /// Returns `None` if any validation step fails (missing magic, wrong version,
    /// schema mismatch, or malformed postcard data).
    fn decode_file(raw: &[u8], schema_version: &str) -> Option<CacheFile> {
        // Need at least 12 bytes: 8 magic + 4 version.
        if raw.len() < 12 {
            return None;
        }
        if &raw[..8] != CACHE_FILE_MAGIC {
            return None;
        }
        let version = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
        if version != CACHE_FILE_VERSION {
            return None;
        }
        let cache_file: CacheFile = postcard::from_bytes(&raw[12..]).ok()?;
        if cache_file.schema_version != schema_version {
            return None;
        }
        Some(cache_file)
    }
}

impl FactsCache for FlatFileCache {
    /// Tier 1: look up by path alone, returning the cached fact if present.
    ///
    /// Deserializes the postcard blob on every call. Returns `None` if the
    /// path is not in the cache or the blob is malformed.
    fn get_by_path(&self, path: &str) -> Option<CachedFileFact> {
        let entries = self.entries.read().expect("entries lock poisoned");
        let entry = entries.get(path)?;
        postcard::from_bytes(&entry.data).ok()
    }

    /// Tier 2: look up by path + content hash.
    ///
    /// Compares the stored 8-byte hash before deserializing, avoiding the
    /// cost of postcard decoding for stale entries.
    fn get_by_content(&self, path: &str, hash: &[u8; 8]) -> Option<CachedFileFact> {
        let entries = self.entries.read().expect("entries lock poisoned");
        let entry = entries.get(path)?;
        if &entry.hash != hash {
            return None;
        }
        postcard::from_bytes(&entry.data).ok()
    }

    /// Buffer a fact for later persistence.
    ///
    /// The fact is appended to an internal pending list and only written to
    /// disk when [`flush`] is called.
    fn put(&self, fact: &CachedFileFact) {
        let mut pending = self.pending.lock().expect("pending lock poisoned");
        pending.push(fact.clone());
    }

    /// Persist all buffered writes and update the stored git revision.
    ///
    /// Merges pending facts into the in-memory map, serializes everything to
    /// a temporary file, fsyncs it, and atomically renames it over the cache
    /// file. This ensures readers never see a partially-written file.
    fn flush(&self, head_rev: Option<&str>) {
        let mut pending = self.pending.lock().expect("pending lock poisoned");
        let mut entries = self.entries.write().expect("entries lock poisoned");

        // Merge pending into entries.
        for fact in pending.drain(..) {
            let data = postcard::to_allocvec(&fact).expect("failed to serialize CachedFileFact");
            entries.insert(
                fact.path.clone(),
                CacheEntry {
                    hash: fact.content_hash,
                    data,
                },
            );
        }

        // Build the CacheFile.
        let cache_file = CacheFile {
            schema_version: self.schema_version.clone(),
            head_rev: head_rev.map(String::from),
            entries: entries
                .iter()
                .map(|(path, entry)| CacheFileEntry {
                    path: path.clone(),
                    hash: entry.hash,
                    data: entry.data.clone(),
                })
                .collect(),
        };

        // Serialize to bytes: magic + version + postcard.
        let postcard_bytes =
            postcard::to_allocvec(&cache_file).expect("failed to serialize CacheFile");
        let mut buf = Vec::with_capacity(12 + postcard_bytes.len());
        buf.extend_from_slice(CACHE_FILE_MAGIC);
        buf.extend_from_slice(&CACHE_FILE_VERSION.to_le_bytes());
        buf.extend_from_slice(&postcard_bytes);

        // Write to temp file, fsync, atomic rename.
        let tmp_path = self.file_path.with_extension("tmp");
        let mut file = std::fs::File::create(&tmp_path).expect("failed to create temp cache file");
        file.write_all(&buf)
            .expect("failed to write temp cache file");
        file.sync_all().expect("failed to fsync temp cache file");
        drop(file);
        std::fs::rename(&tmp_path, &self.file_path).expect("failed to rename temp cache file");

        // Update in-memory revision.
        let mut revision = self.revision.write().expect("revision lock poisoned");
        *revision = head_rev.map(String::from);
    }

    /// Return the stored git revision from the last flush.
    ///
    /// Returns `None` if no flush has occurred, or if the last flush was
    /// called with `None`.
    fn stored_revision(&self) -> Option<String> {
        let revision = self.revision.read().expect("revision lock poisoned");
        revision.clone()
    }
}
