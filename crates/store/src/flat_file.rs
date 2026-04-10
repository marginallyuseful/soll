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
    CacheFile, CacheFileEntry, CachedFileFact, GraphCacheFile, ResolutionCacheFile,
    CACHE_FILE_MAGIC, CACHE_FILE_VERSION,
};

/// Owned OID snapshot entry list used in the pending buffer.
///
/// Each element pairs a workspace-relative path string with a 20-byte git OID.
type OidSnapshotEntries = Vec<(String, [u8; 20])>;

/// Result of streaming-decoding the cache file header and entries.
///
/// Contains the git revision (if stored) and the pre-built HashMap of cache
/// entries. Produced by [`decode_streaming`] which avoids the intermediate
/// `CacheFile` struct allocation.
struct DecodedCache {
    /// Git HEAD revision stored at the last flush, if any.
    revision: Option<String>,
    /// All cache entries keyed by workspace-relative path.
    entries: HashMap<String, CacheEntry>,
}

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
/// An optional OID snapshot file (`<cache>.oids`) stores the git object IDs
/// recorded at the last index run. Its binary format is:
/// `[4-byte count LE] [per entry: 2-byte path_len LE, path bytes, 20-byte OID]`
///
/// Resolution and graph caches are stored as plain postcard bytes in
/// `<cache>.resolutions` and `<cache>.graph` respectively.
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
    /// Buffered OID snapshot waiting for the next `flush`.
    pending_oid_snapshot: Mutex<Option<OidSnapshotEntries>>,
    /// Buffered resolution cache waiting for the next `flush`.
    pending_resolution_cache: Mutex<Option<ResolutionCacheFile>>,
    /// Buffered graph cache waiting for the next `flush`.
    pending_graph_cache: Mutex<Option<GraphCacheFile>>,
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
    /// 3. Streams postcard fields (schema_version, head_rev, entries) directly
    ///    into the HashMap — no intermediate `CacheFile` allocation.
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

        let (entries, revision) = if let Ok(raw) = std::fs::read(file_path) {
            match Self::decode_streaming(&raw, schema_version) {
                Some(decoded) => (decoded.entries, decoded.revision),
                None => (HashMap::new(), None),
            }
        } else {
            (HashMap::new(), None)
        };

        Ok(Self {
            file_path: file_path.to_path_buf(),
            entries: RwLock::new(entries),
            pending: Mutex::new(Vec::new()),
            pending_oid_snapshot: Mutex::new(None),
            pending_resolution_cache: Mutex::new(None),
            pending_graph_cache: Mutex::new(None),
            schema_version: schema_version.to_string(),
            revision: RwLock::new(revision),
        })
    }

    /// Stream-decode a cache file directly into a HashMap, avoiding the
    /// intermediate `CacheFile` struct and its `Vec<CacheFileEntry>` allocation.
    ///
    /// Reads the postcard payload field-by-field using `take_from_bytes`:
    /// 1. `schema_version: String` — validated against the expected version.
    /// 2. `head_rev: Option<String>` — stored git revision.
    /// 3. Entry count (varint) — the length prefix of the `entries` Vec.
    /// 4. Each `CacheFileEntry` — deserialized one at a time and inserted
    ///    directly into the HashMap.
    ///
    /// Returns `None` if any validation or deserialization step fails.
    fn decode_streaming(raw: &[u8], schema_version: &str) -> Option<DecodedCache> {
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

        let payload = &raw[12..];

        // Deserialize schema_version field.
        let (stored_schema, remainder): (String, &[u8]) =
            postcard::take_from_bytes(payload).ok()?;
        if stored_schema != schema_version {
            return None;
        }

        // Deserialize head_rev field.
        let (head_rev, remainder): (Option<String>, &[u8]) =
            postcard::take_from_bytes(remainder).ok()?;

        // Deserialize the Vec length prefix (varint) for entries.
        // Postcard encodes Vec length as a varint before the elements.
        let (entry_count, mut remainder): (u32, &[u8]) = Self::decode_varint(remainder)?;

        // Deserialize each entry directly into the HashMap.
        let mut entries = HashMap::with_capacity(entry_count as usize);
        for _ in 0..entry_count {
            let (entry, rest): (CacheFileEntry, &[u8]) =
                postcard::take_from_bytes(remainder).ok()?;
            remainder = rest;
            entries.insert(
                entry.path,
                CacheEntry {
                    hash: entry.hash,
                    data: entry.data,
                },
            );
        }

        Some(DecodedCache {
            revision: head_rev,
            entries,
        })
    }

    /// Decode a postcard varint (LEB128-style) from the front of a byte slice.
    ///
    /// Postcard uses a variable-length encoding where each byte contributes
    /// 7 data bits and the MSB signals continuation. Returns the decoded u32
    /// and the remaining bytes, or `None` if the slice is too short or the
    /// varint exceeds 5 bytes.
    fn decode_varint(bytes: &[u8]) -> Option<(u32, &[u8])> {
        let mut result: u32 = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            if i >= 5 {
                // Varint too long for u32.
                return None;
            }
            result |= ((byte & 0x7F) as u32) << (7 * i);
            if byte & 0x80 == 0 {
                return Some((result, &bytes[i + 1..]));
            }
        }
        None
    }

    /// Return the path where the OID snapshot file is stored.
    ///
    /// The snapshot is kept next to the main cache file with a `.oids`
    /// extension, e.g. `/tmp/cache.oids` for `/tmp/cache.bin`.
    fn oid_snapshot_path(&self) -> PathBuf {
        self.file_path.with_extension("oids")
    }

    /// Return the path where the resolution cache file is stored.
    ///
    /// Kept next to the main cache file with a `.resolutions` extension,
    /// e.g. `.filescope/cache.resolutions` for `.filescope/cache.bin`.
    fn resolution_cache_path(&self) -> PathBuf {
        self.file_path.with_extension("resolutions")
    }

    /// Return the path where the graph cache file is stored.
    ///
    /// Kept next to the main cache file with a `.graph` extension,
    /// e.g. `.filescope/cache.graph` for `.filescope/cache.bin`.
    fn graph_cache_path(&self) -> PathBuf {
        self.file_path.with_extension("graph")
    }

    /// Write a postcard-serialized value to a path atomically via temp+fsync+rename.
    ///
    /// The temp file is given a `.tmp` extension derived from the target path.
    /// I/O errors are printed to stderr rather than panicking — cache writes
    /// are best-effort and a failed flush just means a cold start next run.
    fn atomic_write_postcard<T: serde::Serialize>(path: &Path, value: &T, label: &str) {
        let encoded = match postcard::to_allocvec(value) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("filescope: {label} serialize failed: {e}");
                return;
            }
        };
        let file_name = path
            .file_name()
            .expect("cache path must have a file name")
            .to_string_lossy();
        let tmp_path = path.with_file_name(format!("{file_name}.tmp"));
        match std::fs::File::create(&tmp_path) {
            Ok(mut f) => {
                if f.write_all(&encoded).is_ok() && f.sync_all().is_ok() {
                    drop(f);
                    if let Err(e) = std::fs::rename(&tmp_path, path) {
                        eprintln!("filescope: {label} flush failed (rename): {e}");
                    }
                } else {
                    eprintln!("filescope: {label} flush failed (write/fsync)");
                }
            }
            Err(e) => {
                eprintln!("filescope: {label} flush failed (create): {e}");
            }
        }
    }

    /// Encode an OID snapshot to its binary representation.
    ///
    /// Binary format:
    /// `[4-byte count LE] [per entry: 2-byte path_len LE, path bytes, 20-byte OID]`
    fn encode_oid_snapshot(entries: &OidSnapshotEntries) -> Vec<u8> {
        let count = entries.len() as u32;
        // Pre-allocate: 4 bytes count + per entry (2 + path_len + 20).
        let total = 4 + entries.iter().map(|(p, _)| 2 + p.len() + 20).sum::<usize>();
        let mut buf = Vec::with_capacity(total);
        buf.extend_from_slice(&count.to_le_bytes());
        for (path, oid) in entries {
            let path_len = path.len() as u16;
            buf.extend_from_slice(&path_len.to_le_bytes());
            buf.extend_from_slice(path.as_bytes());
            buf.extend_from_slice(oid);
        }
        buf
    }

    /// Decode an OID snapshot from its binary representation.
    ///
    /// Returns `None` if the bytes are too short or malformed. On success
    /// returns a `HashMap` mapping path strings to 20-byte OIDs.
    fn decode_oid_snapshot(data: &[u8]) -> Option<HashMap<String, [u8; 20]>> {
        if data.len() < 4 {
            return None;
        }
        let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let mut pos = 4;
        let mut map = HashMap::with_capacity(count);
        for _ in 0..count {
            if pos + 2 > data.len() {
                return None;
            }
            let path_len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
            pos += 2;
            if pos + path_len + 20 > data.len() {
                return None;
            }
            let path = std::str::from_utf8(&data[pos..pos + path_len])
                .ok()?
                .to_string();
            pos += path_len;
            let mut oid = [0u8; 20];
            oid.copy_from_slice(&data[pos..pos + 20]);
            pos += 20;
            map.insert(path, oid);
        }
        Some(map)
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
    ///
    /// If a pending OID snapshot has been registered via `store_oid_snapshot`,
    /// it is written atomically to `<cache>.oids` in the same flush pass.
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
        // I/O errors are logged rather than panicking — the cache is best-effort
        // and a failed flush just means a cold start on the next invocation.
        let tmp_path = self.file_path.with_extension("tmp");
        let mut file = match std::fs::File::create(&tmp_path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("filescope: cache flush failed (create): {e}");
                return;
            }
        };
        if let Err(e) = file.write_all(&buf) {
            eprintln!("filescope: cache flush failed (write): {e}");
            return;
        }
        if let Err(e) = file.sync_all() {
            eprintln!("filescope: cache flush failed (fsync): {e}");
            return;
        }
        drop(file);
        if let Err(e) = std::fs::rename(&tmp_path, &self.file_path) {
            eprintln!("filescope: cache flush failed (rename): {e}");
            return;
        }

        // Update in-memory revision.
        let mut revision = self.revision.write().expect("revision lock poisoned");
        *revision = head_rev.map(String::from);

        // Write pending OID snapshot if present.
        let mut oid_pending = self
            .pending_oid_snapshot
            .lock()
            .expect("pending_oid_snapshot lock poisoned");
        if let Some(snapshot) = oid_pending.take() {
            let encoded = Self::encode_oid_snapshot(&snapshot);
            let oids_path = self.oid_snapshot_path();
            let oids_tmp = oids_path.with_extension("oids.tmp");
            match std::fs::File::create(&oids_tmp) {
                Ok(mut f) => {
                    if f.write_all(&encoded).is_ok() && f.sync_all().is_ok() {
                        drop(f);
                        if let Err(e) = std::fs::rename(&oids_tmp, &oids_path) {
                            eprintln!("filescope: oid snapshot flush failed (rename): {e}");
                        }
                    } else {
                        eprintln!("filescope: oid snapshot flush failed (write/fsync)");
                    }
                }
                Err(e) => {
                    eprintln!("filescope: oid snapshot flush failed (create): {e}");
                }
            }
        }

        // Write pending resolution cache if present.
        let mut res_pending = self
            .pending_resolution_cache
            .lock()
            .expect("pending_resolution_cache lock poisoned");
        if let Some(cache) = res_pending.take() {
            let path = self.resolution_cache_path();
            Self::atomic_write_postcard(&path, &cache, "resolution cache");
        }

        // Write pending graph cache if present.
        let mut graph_pending = self
            .pending_graph_cache
            .lock()
            .expect("pending_graph_cache lock poisoned");
        if let Some(cache) = graph_pending.take() {
            let path = self.graph_cache_path();
            Self::atomic_write_postcard(&path, &cache, "graph cache");
        }
    }

    /// Return the stored git revision from the last flush.
    ///
    /// Returns `None` if no flush has occurred, or if the last flush was
    /// called with `None`.
    fn stored_revision(&self) -> Option<String> {
        let revision = self.revision.read().expect("revision lock poisoned");
        revision.clone()
    }

    /// Buffer an OID snapshot to be written on the next `flush`.
    ///
    /// The entries are cloned from the caller's slices into owned storage.
    /// Calling this method multiple times before `flush` replaces the previous
    /// snapshot; only the last call's data is persisted.
    fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]) {
        let owned: Vec<(String, [u8; 20])> = entries
            .iter()
            .map(|(path, oid)| (path.to_string(), **oid))
            .collect();
        let mut guard = self
            .pending_oid_snapshot
            .lock()
            .expect("pending_oid_snapshot lock poisoned");
        *guard = Some(owned);
    }

    /// Load the OID snapshot written by the last `flush`.
    ///
    /// Reads the `.oids` file from disk and decodes the binary format. Returns
    /// `None` if the file does not exist or is malformed.
    fn load_oid_snapshot(&self) -> Option<std::collections::HashMap<String, [u8; 20]>> {
        let data = std::fs::read(self.oid_snapshot_path()).ok()?;
        Self::decode_oid_snapshot(&data)
    }

    /// Load the resolution cache from `.filescope/cache.resolutions`.
    ///
    /// Reads and postcard-deserializes the file. Returns `None` if the file
    /// does not exist or is malformed. The caller must verify the
    /// `invalidation_key` before using the returned entries.
    fn load_resolution_cache(&self) -> Option<crate::types::ResolutionCacheFile> {
        let data = std::fs::read(self.resolution_cache_path()).ok()?;
        postcard::from_bytes(&data).ok()
    }

    /// Buffer a resolution cache for atomic write on the next `flush`.
    ///
    /// Replaces any previously buffered resolution cache. The actual write
    /// to `.filescope/cache.resolutions` happens in `flush`.
    fn store_resolution_cache(&self, cache: &crate::types::ResolutionCacheFile) {
        let mut guard = self
            .pending_resolution_cache
            .lock()
            .expect("pending_resolution_cache lock poisoned");
        *guard = Some(cache.clone());
    }

    /// Load the graph cache from `.filescope/cache.graph`.
    ///
    /// Reads and postcard-deserializes the file. Returns `None` if the file
    /// does not exist or is malformed. The caller must verify the
    /// `invalidation_key` before using the returned data.
    fn load_graph_cache(&self) -> Option<crate::types::GraphCacheFile> {
        let data = std::fs::read(self.graph_cache_path()).ok()?;
        postcard::from_bytes(&data).ok()
    }

    /// Buffer a graph cache for atomic write on the next `flush`.
    ///
    /// Replaces any previously buffered graph cache. The actual write
    /// to `.filescope/cache.graph` happens in `flush`.
    fn store_graph_cache(&self, cache: &crate::types::GraphCacheFile) {
        let mut guard = self
            .pending_graph_cache
            .lock()
            .expect("pending_graph_cache lock poisoned");
        *guard = Some(cache.clone());
    }
}
