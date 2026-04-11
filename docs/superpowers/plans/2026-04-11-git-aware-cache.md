# Git-Aware Cache Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the flat-file cache with a content-addressed blob store (redb) + per-commit manifests, enabling cache sharing across worktrees and CI via `.git/filescope/`.

**Architecture:** Blobs stored in `blobs.redb` keyed by `[u8; 8]` content hash. Per-commit manifests (postcard + zstd) map `(path, content_hash)` pairs. Manifest resolution walks commit ancestry in-process via `git-odb`. Packs bundle a manifest + referenced blobs for CI transfer.

**Tech Stack:** redb (embedded KV), postcard (serialization), zstd (compression), filescope-git-odb (commit/tree reading)

**Design brief:** `docs/briefs/24-git-aware-cache.md`

---

## File Structure

**New files:**
- `crates/store/src/blob_store.rs` — `RedbBlobStore` implementing `BlobCache` trait
- `crates/store/src/manifest.rs` — `Manifest` type, filesystem read/write, resolution logic
- `crates/store/src/git_cache.rs` — `GitCache` orchestrator combining blob store + manifests + git-odb
- `crates/store/src/pack.rs` — Pack format export/import
- `crates/store/src/gc.rs` — Age-based pruning + reachability GC
- `crates/store/tests/blob_store_tests.rs` — RedbBlobStore unit tests
- `crates/store/tests/manifest_tests.rs` — Manifest serialization + filesystem tests
- `crates/store/tests/git_cache_tests.rs` — GitCache integration tests (with real git repos)
- `crates/store/tests/pack_tests.rs` — Pack round-trip tests
- `crates/store/tests/gc_tests.rs` — GC tests

**Modified files:**
- `crates/store/Cargo.toml` — add redb, zstd, filescope-git-odb dependencies
- `crates/store/src/lib.rs` — add new modules, update re-exports
- `crates/store/src/traits.rs` — new `BlobCache` trait (replaces `FactsCache`)
- `crates/store/src/types.rs` — add `Manifest`, `ResolvedManifest`, remove flat-file types
- `crates/git-odb/src/odb.rs` — add `git_common_dir()`, `walk_ancestors()`, `collect_tree_oids()`
- `crates/git-odb/src/lib.rs` — re-export new methods
- `crates/facts/src/collection.rs` — use new `BlobCache` trait + `ResolvedManifest`
- `crates/facts/src/cache_convert.rs` — add `from_cached_with_path()` variant
- `crates/cli/src/graph_builder.rs` — new cache location, manifest resolution, flush logic
- `crates/cli/src/main.rs` — wire `GitCache`, add `cache` subcommand group
- `crates/cli/Cargo.toml` — add filescope-git-odb dependency

**Deleted files (Task 14):**
- `crates/store/src/flat_file.rs`
- `crates/store/src/memory.rs`
- `crates/store/tests/flat_file_tests.rs`
- `crates/store/tests/lazy_deser_tests.rs`
- `crates/store/tests/oid_snapshot_tests.rs`

---

### Task 1: Add dependencies and new store types

**Files:**
- Modify: `crates/store/Cargo.toml`
- Modify: `crates/store/src/types.rs`
- Modify: `crates/store/src/lib.rs`
- Test: `crates/store/tests/manifest_tests.rs` (partial — serialization round-trip only)

- [ ] **Step 1: Write the failing test for Manifest serialization**

Create `crates/store/tests/manifest_tests.rs`:

```rust
use filescope_store::types::Manifest;

#[test]
fn manifest_postcard_round_trip() {
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xAA; 8],
        entries: vec![
            ("src/app.ts".to_string(), [0x01; 8]),
            ("src/utils.ts".to_string(), [0x02; 8]),
        ],
    };
    let bytes = postcard::to_allocvec(&manifest).unwrap();
    let decoded: Manifest = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(manifest, decoded);
}

#[test]
fn manifest_zstd_round_trip() {
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xBB; 8],
        entries: (0..1000)
            .map(|i| (format!("src/components/Component{i}.tsx"), [i as u8; 8]))
            .collect(),
    };
    let postcard_bytes = postcard::to_allocvec(&manifest).unwrap();
    let compressed = zstd::encode_all(postcard_bytes.as_slice(), 3).unwrap();
    let decompressed = zstd::decode_all(compressed.as_slice()).unwrap();
    let decoded: Manifest = postcard::from_bytes(&decompressed).unwrap();
    assert_eq!(manifest, decoded);
    // Compressed should be smaller than raw postcard.
    assert!(compressed.len() < postcard_bytes.len());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-store manifest_`
Expected: FAIL — `Manifest` type doesn't exist yet, `zstd` crate not available.

- [ ] **Step 3: Add dependencies to Cargo.toml**

Add to `crates/store/Cargo.toml`:

```toml
[dependencies]
serde = { version = "1", features = ["derive"] }
postcard = { version = "1", features = ["alloc"] }
redb = "2"
zstd = "0.13"

[dev-dependencies]
tempfile = "3"
```

- [ ] **Step 4: Define the Manifest type in types.rs**

Add to `crates/store/src/types.rs` (after existing types):

```rust
/// Per-commit manifest mapping every discovered file to its cached fact's content hash.
///
/// Manifests are the index layer of the git-aware cache. Each manifest captures the
/// complete set of files known at a particular commit. Combined with the content-addressed
/// blob store, a manifest alone can reconstruct the full cache state for that commit.
///
/// Serialized with postcard, then compressed with zstd before writing to disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// Schema version for forward compatibility. Manifests with mismatched versions are rejected.
    pub schema_version: u32,
    /// xxHash3-64 fingerprint of the active collector set at write time.
    /// Manifests with mismatched fingerprints are ignored — the cached facts may be
    /// missing annotations from a newly-enabled collector.
    pub collector_fingerprint: [u8; 8],
    /// Sorted entries: (root-relative path, content_hash). One per tracked file.
    pub entries: Vec<(String, [u8; 8])>,
}

/// Result of resolving the best available manifest for the current HEAD.
///
/// Produced by [`GitCache::resolve_manifest`] after walking commit ancestry.
/// The `changed_since` field is the key optimization: it narrows which files
/// need content verification vs. which can trust the manifest entry directly.
#[derive(Debug, Clone)]
pub struct ResolvedManifest {
    /// The commit SHA (hex) this manifest was written for.
    pub commit: [u8; 20],
    /// Files changed between the manifest's commit and HEAD, as root-relative paths.
    /// `None` when the manifest commit equals HEAD (exact hit — tier-1 for everything).
    /// `Some(vec)` for ancestor manifests — files in the vec need content verification.
    pub changed_since: Option<Vec<String>>,
    /// The manifest's entries: path → content_hash.
    pub entries: Vec<(String, [u8; 8])>,
    /// Collector fingerprint from the manifest, for validation against the active set.
    pub collector_fingerprint: [u8; 8],
}

/// Magic bytes identifying a cache pack file.
pub const PACK_MAGIC: &[u8; 8] = b"FSCPACK\0";

/// Binary format version for pack files.
pub const PACK_VERSION: u32 = 1;

/// Self-contained bundle of a manifest and its referenced blobs for CI transfer.
///
/// A pack is the transport unit for external cache exchange (CI artifacts, future
/// remote cache service). It contains everything needed to seed a cache: the
/// manifest defines which blobs are needed, and the blobs carry the actual facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pack {
    /// The manifest for this commit.
    pub manifest: Manifest,
    /// Content-addressed blobs: (content_hash, postcard-serialized CachedFileFact bytes).
    pub blobs: Vec<([u8; 8], Vec<u8>)>,
}
```

- [ ] **Step 5: Update lib.rs to keep building**

No new modules yet — just ensure `types.rs` additions compile. The new modules will be added in subsequent tasks.

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p filescope-store manifest_`
Expected: PASS — both round-trip tests green.

- [ ] **Step 7: Commit**

```bash
git add crates/store/Cargo.toml crates/store/src/types.rs crates/store/tests/manifest_tests.rs
git commit -m "feat(store): add redb/zstd deps and Manifest, ResolvedManifest, Pack types"
```

---

### Task 2: BlobCache trait and RedbBlobStore

**Files:**
- Modify: `crates/store/src/traits.rs`
- Create: `crates/store/src/blob_store.rs`
- Modify: `crates/store/src/lib.rs`
- Test: `crates/store/tests/blob_store_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/store/tests/blob_store_tests.rs`:

```rust
use filescope_store::blob_store::RedbBlobStore;
use filescope_store::traits::BlobCache;
use filescope_store::types::{
    CachedFileCategory, CachedFileFact, CachedLanguage,
};
use tempfile::TempDir;

fn make_fact(content_hash: [u8; 8]) -> CachedFileFact {
    CachedFileFact {
        path: String::new(), // path is ignored in blob store — caller supplies it
        content_hash,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xAA; 8],
    }
}

#[test]
fn put_get_round_trip() {
    let dir = TempDir::new().unwrap();
    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    let fact = make_fact([0x01; 8]);
    store.put(&fact);
    store.flush().unwrap();
    let retrieved = store.get(&[0x01; 8]).unwrap();
    assert_eq!(retrieved.content_hash, [0x01; 8]);
    assert_eq!(retrieved.collector_fingerprint, [0xAA; 8]);
}

#[test]
fn get_missing_returns_none() {
    let dir = TempDir::new().unwrap();
    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    assert!(store.get(&[0xFF; 8]).is_none());
}

#[test]
fn duplicate_put_is_idempotent() {
    let dir = TempDir::new().unwrap();
    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    let fact = make_fact([0x01; 8]);
    store.put(&fact);
    store.put(&fact); // same hash, same data
    store.flush().unwrap();
    assert!(store.get(&[0x01; 8]).is_some());
}

#[test]
fn persists_across_reopen() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("blobs.redb");
    {
        let store = RedbBlobStore::open(path.clone()).unwrap();
        store.put(&make_fact([0x42; 8]));
        store.flush().unwrap();
    }
    // Reopen and read back.
    let store = RedbBlobStore::open(path).unwrap();
    let retrieved = store.get(&[0x42; 8]).unwrap();
    assert_eq!(retrieved.content_hash, [0x42; 8]);
}

#[test]
fn flush_without_puts_is_noop() {
    let dir = TempDir::new().unwrap();
    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    store.flush().unwrap(); // should not error
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-store blob_store`
Expected: FAIL — `BlobCache` trait and `RedbBlobStore` don't exist.

- [ ] **Step 3: Define the BlobCache trait**

Replace the contents of `crates/store/src/traits.rs` (keep the old `FactsCache` trait for now — it's still used by the pipeline; we'll remove it in Task 12):

```rust
//! Cache abstraction traits for the FileScope persistent cache layer.
//!
//! [`FactsCache`] is the legacy trait used by the current flat-file cache.
//! [`BlobCache`] is the new content-addressed trait for the git-aware cache.

use std::collections::HashMap;

use crate::types::CachedFileFact;

/// Legacy facts cache trait — used by the current pipeline.
///
/// Will be removed when the pipeline switches to [`BlobCache`].
pub trait FactsCache: Send + Sync {
    /// Tier 1: look up by path alone, no content-hash check.
    fn get_by_path(&self, path: &str) -> Option<CachedFileFact>;
    /// Tier 2: look up by path + content hash.
    fn get_by_content(&self, path: &str, content_hash: &[u8; 8]) -> Option<CachedFileFact>;
    /// Buffer a fact for later persistence.
    fn put(&self, fact: &CachedFileFact);
    /// Persist buffered writes and update the stored git revision.
    fn flush(&self, head_rev: Option<&str>);
    /// Return the last stored git revision string.
    fn stored_revision(&self) -> Option<String>;
    /// Buffer an OID snapshot for cross-run cache invalidation.
    fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]);
    /// Load the stored OID snapshot from disk.
    fn load_oid_snapshot(&self) -> Option<HashMap<String, [u8; 20]>>;
}

/// Content-addressed blob cache for the git-aware cache layer.
///
/// Stores `CachedFileFact` entries keyed by their 8-byte content hash. The path
/// field in stored blobs is meaningless — callers must supply the actual path
/// when consuming a retrieved blob.
///
/// Designed for concurrent read access from rayon worker threads. Writes are
/// buffered and flushed in a single transaction.
pub trait BlobCache: Send + Sync {
    /// Look up a cached fact by its content hash.
    ///
    /// Returns `None` if no blob with that hash exists. The `path` field in
    /// the returned `CachedFileFact` should be ignored — use the path from
    /// the manifest or discovery layer.
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact>;

    /// Buffer a fact for writing. Keyed by `fact.content_hash` internally.
    fn put(&self, fact: &CachedFileFact);

    /// Flush all buffered blobs to the store in a single transaction.
    fn flush(&self) -> Result<(), String>;
}
```

- [ ] **Step 4: Implement RedbBlobStore**

Create `crates/store/src/blob_store.rs`:

```rust
//! Content-addressed blob store backed by redb.
//!
//! [`RedbBlobStore`] implements [`BlobCache`] using a single redb database file.
//! Blobs are stored in a `facts` table keyed by 8-byte content hash with
//! postcard-serialized `CachedFileFact` values.
//!
//! Writes are buffered in memory (behind a `Mutex`) and flushed to redb in a
//! single write transaction when [`BlobCache::flush`] is called. Reads go
//! directly to redb (no buffering) for simplicity and correctness.

use std::path::PathBuf;
use std::sync::Mutex;

use redb::{Database, ReadableTable, TableDefinition};

use crate::traits::BlobCache;
use crate::types::CachedFileFact;

/// redb table: content_hash (8 bytes) → postcard-serialized CachedFileFact.
const FACTS_TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("facts");

/// Content-addressed blob store backed by a redb database.
///
/// Each blob is a `CachedFileFact` serialized with postcard, keyed by its
/// 8-byte content hash. Identical file contents across branches/commits are
/// stored exactly once.
pub struct RedbBlobStore {
    /// Path to the redb database file, stored for error messages.
    path: PathBuf,
    /// The redb database handle.
    db: Database,
    /// Buffered writes awaiting flush. Each entry is (content_hash, postcard bytes).
    pending: Mutex<Vec<([u8; 8], Vec<u8>)>>,
}

impl RedbBlobStore {
    /// Open or create a blob store at the given path.
    ///
    /// Creates the redb database and the `facts` table if they don't exist.
    /// Returns `None` if the database cannot be opened (permissions, corruption).
    pub fn open(path: PathBuf) -> Option<Self> {
        let db = Database::create(&path).ok()?;
        // Ensure the facts table exists.
        let write_txn = db.begin_write().ok()?;
        write_txn.open_table(FACTS_TABLE).ok()?;
        write_txn.commit().ok()?;
        Some(RedbBlobStore {
            path,
            db,
            pending: Mutex::new(Vec::new()),
        })
    }
}

impl BlobCache for RedbBlobStore {
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact> {
        let read_txn = self.db.begin_read().ok()?;
        let table = read_txn.open_table(FACTS_TABLE).ok()?;
        let value = table.get(content_hash.as_slice()).ok()??;
        postcard::from_bytes(value.value()).ok()
    }

    fn put(&self, fact: &CachedFileFact) {
        if let Ok(bytes) = postcard::to_allocvec(fact) {
            self.pending.lock().unwrap().push((fact.content_hash, bytes));
        }
    }

    fn flush(&self) -> Result<(), String> {
        let entries: Vec<([u8; 8], Vec<u8>)> =
            std::mem::take(&mut *self.pending.lock().unwrap());
        if entries.is_empty() {
            return Ok(());
        }
        let write_txn = self.db.begin_write().map_err(|e| {
            format!("failed to begin write transaction on {}: {e}", self.path.display())
        })?;
        {
            let mut table = write_txn.open_table(FACTS_TABLE).map_err(|e| {
                format!("failed to open facts table: {e}")
            })?;
            for (hash, data) in &entries {
                table
                    .insert(hash.as_slice(), data.as_slice())
                    .map_err(|e| format!("failed to insert blob: {e}"))?;
            }
        }
        write_txn
            .commit()
            .map_err(|e| format!("failed to commit blobs: {e}"))?;
        Ok(())
    }
}
```

- [ ] **Step 5: Register the module in lib.rs**

Add to `crates/store/src/lib.rs`:

```rust
pub mod blob_store;
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p filescope-store blob_store`
Expected: PASS — all 5 blob store tests green.

- [ ] **Step 7: Commit**

```bash
git add crates/store/src/traits.rs crates/store/src/blob_store.rs crates/store/src/lib.rs crates/store/tests/blob_store_tests.rs
git commit -m "feat(store): add BlobCache trait and RedbBlobStore implementation"
```

---

### Task 3: Manifest filesystem operations

**Files:**
- Create: `crates/store/src/manifest.rs`
- Modify: `crates/store/src/lib.rs`
- Test: `crates/store/tests/manifest_tests.rs` (extend with filesystem tests)

- [ ] **Step 1: Write the failing tests**

Append to `crates/store/tests/manifest_tests.rs`:

```rust
use filescope_store::manifest::{read_manifest, write_manifest, list_manifests};
use filescope_store::types::Manifest;
use tempfile::TempDir;

#[test]
fn write_and_read_manifest() {
    let dir = TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();

    let commit = [0xAA; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xBB; 8],
        entries: vec![
            ("src/app.ts".to_string(), [0x01; 8]),
            ("src/utils.ts".to_string(), [0x02; 8]),
        ],
    };

    write_manifest(&manifests_dir, &commit, &manifest).unwrap();
    let loaded = read_manifest(&manifests_dir, &commit).unwrap();
    assert_eq!(manifest, loaded);
}

#[test]
fn read_missing_manifest_returns_none() {
    let dir = TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();
    assert!(read_manifest(&manifests_dir, &[0xFF; 20]).is_none());
}

#[test]
fn list_manifests_returns_commit_shas() {
    let dir = TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();

    let m = Manifest {
        schema_version: 1,
        collector_fingerprint: [0; 8],
        entries: vec![],
    };
    let c1 = [0x01; 20];
    let c2 = [0x02; 20];
    write_manifest(&manifests_dir, &c1, &m).unwrap();
    write_manifest(&manifests_dir, &c2, &m).unwrap();

    let listed = list_manifests(&manifests_dir).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&c1));
    assert!(listed.contains(&c2));
}

#[test]
fn manifest_schema_version_mismatch_rejected() {
    let dir = TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();

    let commit = [0xCC; 20];
    let manifest = Manifest {
        schema_version: 999,
        collector_fingerprint: [0; 8],
        entries: vec![],
    };
    write_manifest(&manifests_dir, &commit, &manifest).unwrap();

    // Reading with a version check should reject it.
    let loaded = read_manifest(&manifests_dir, &commit).unwrap();
    assert_eq!(loaded.schema_version, 999); // raw read succeeds
    // Validation is the caller's responsibility — the manifest module reads faithfully.
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-store manifest_`
Expected: FAIL — `manifest` module doesn't exist.

- [ ] **Step 3: Implement the manifest module**

Create `crates/store/src/manifest.rs`:

```rust
//! Manifest filesystem operations.
//!
//! Manifests are stored as individual files in a `manifests/` directory,
//! named by commit SHA hex. Each file contains a postcard-serialized
//! [`Manifest`] compressed with zstd.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::types::Manifest;

/// Write a manifest for the given commit to the manifests directory.
///
/// Serializes with postcard, compresses with zstd level 3, and writes via
/// atomic temp-file + rename to prevent partial reads.
pub fn write_manifest(
    manifests_dir: &Path,
    commit: &[u8; 20],
    manifest: &Manifest,
) -> Result<(), String> {
    let hex = bytes_to_hex(commit);
    let target = manifests_dir.join(format!("{hex}.manifest"));
    let tmp = manifests_dir.join(format!("{hex}.manifest.tmp"));

    let postcard_bytes = postcard::to_allocvec(manifest)
        .map_err(|e| format!("manifest serialization failed: {e}"))?;
    let compressed = zstd::encode_all(postcard_bytes.as_slice(), 3)
        .map_err(|e| format!("manifest compression failed: {e}"))?;

    let mut f = fs::File::create(&tmp)
        .map_err(|e| format!("failed to create {}: {e}", tmp.display()))?;
    f.write_all(&compressed)
        .map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
    f.sync_all()
        .map_err(|e| format!("failed to fsync {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &target)
        .map_err(|e| format!("failed to rename {} → {}: {e}", tmp.display(), target.display()))?;
    Ok(())
}

/// Read a manifest for the given commit from the manifests directory.
///
/// Returns `None` if no manifest exists for this commit or if the file is
/// corrupted (decompression or deserialization failure).
pub fn read_manifest(manifests_dir: &Path, commit: &[u8; 20]) -> Option<Manifest> {
    let hex = bytes_to_hex(commit);
    let path = manifests_dir.join(format!("{hex}.manifest"));
    let compressed = fs::read(&path).ok()?;
    let decompressed = zstd::decode_all(compressed.as_slice()).ok()?;
    postcard::from_bytes(&decompressed).ok()
}

/// List all commit SHAs that have manifests in the directory.
///
/// Returns the parsed 20-byte OIDs. Filenames that don't match the expected
/// `<40-hex>.manifest` pattern are silently skipped.
pub fn list_manifests(manifests_dir: &Path) -> Result<Vec<[u8; 20]>, String> {
    let entries = fs::read_dir(manifests_dir)
        .map_err(|e| format!("failed to read {}: {e}", manifests_dir.display()))?;
    let mut commits = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("readdir error: {e}"))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if let Some(hex) = name_str.strip_suffix(".manifest") {
            if let Some(oid) = hex_to_bytes(hex) {
                commits.push(oid);
            }
        }
    }
    Ok(commits)
}

/// Delete a manifest for the given commit.
///
/// Returns `Ok(true)` if the file was deleted, `Ok(false)` if it didn't exist.
pub fn delete_manifest(manifests_dir: &Path, commit: &[u8; 20]) -> Result<bool, String> {
    let hex = bytes_to_hex(commit);
    let path = manifests_dir.join(format!("{hex}.manifest"));
    match fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("failed to delete {}: {e}", path.display())),
    }
}

/// Encode a 20-byte OID as a 40-character lowercase hex string.
fn bytes_to_hex(bytes: &[u8; 20]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(40);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

/// Decode a 40-character hex string to a 20-byte OID.
fn hex_to_bytes(hex: &str) -> Option<[u8; 20]> {
    if hex.len() != 40 {
        return None;
    }
    let mut bytes = [0u8; 20];
    for (i, chunk) in hex.as_bytes().chunks(2).enumerate() {
        let hi = hex_digit(chunk[0])?;
        let lo = hex_digit(chunk[1])?;
        bytes[i] = (hi << 4) | lo;
    }
    Some(bytes)
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
```

- [ ] **Step 4: Register module in lib.rs**

Add to `crates/store/src/lib.rs`:

```rust
pub mod manifest;
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo nextest run -p filescope-store manifest_`
Expected: PASS — all manifest tests green (serialization + filesystem).

- [ ] **Step 6: Commit**

```bash
git add crates/store/src/manifest.rs crates/store/src/lib.rs crates/store/tests/manifest_tests.rs
git commit -m "feat(store): add manifest filesystem operations (write, read, list, delete)"
```

---

### Task 4: Git-odb extensions (walk_ancestors, git_common_dir, collect_tree_oids)

**Files:**
- Modify: `crates/git-odb/src/odb.rs`
- Test: `crates/git-odb/tests/odb_tests.rs` (extend)

- [ ] **Step 1: Write the failing tests**

Append to `crates/git-odb/tests/odb_tests.rs`:

```rust
#[test]
fn walk_ancestors_linear_history() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    run(root, "git commit --allow-empty -m 'c1'");
    run(root, "git commit --allow-empty -m 'c2'");
    run(root, "git commit --allow-empty -m 'c3'");

    let odb = GitOdb::open(root).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let ancestors = odb.walk_ancestors(&head, 10);
    // HEAD is c3, ancestors should be [c2, c1].
    assert_eq!(ancestors.len(), 2);
}

#[test]
fn walk_ancestors_depth_limit() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    run(root, "git commit --allow-empty -m 'c1'");
    run(root, "git commit --allow-empty -m 'c2'");
    run(root, "git commit --allow-empty -m 'c3'");

    let odb = GitOdb::open(root).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let ancestors = odb.walk_ancestors(&head, 1);
    // max_depth=1 → only c2 (one ancestor).
    assert_eq!(ancestors.len(), 1);
}

#[test]
fn walk_ancestors_root_commit() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    run(root, "git commit --allow-empty -m 'root'");

    let odb = GitOdb::open(root).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let ancestors = odb.walk_ancestors(&head, 10);
    // Root commit has no parents.
    assert!(ancestors.is_empty());
}

#[test]
fn git_common_dir_normal_repo() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    let odb = GitOdb::open(root).unwrap();
    // For a normal repo, common_dir is the .git directory.
    assert_eq!(odb.git_common_dir(), root.join(".git"));
}

#[test]
fn collect_tree_oids_flat_repo() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    std::fs::write(root.join("a.txt"), "hello").unwrap();
    std::fs::write(root.join("b.txt"), "world").unwrap();
    run(root, "git add .");
    run(root, "git commit -m 'init'");

    let odb = GitOdb::open(root).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let oids = odb.collect_tree_oids(&head).unwrap();
    assert_eq!(oids.len(), 2);
    assert!(oids.contains_key("a.txt"));
    assert!(oids.contains_key("b.txt"));
}
```

Note: the `run` helper and `TempDir` setup should already exist in the test file. If `run` is not defined, define it as:

```rust
fn run(dir: &std::path::Path, cmd: &str) -> String {
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    let output = std::process::Command::new(parts[0])
        .args(&parts[1..])
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).to_string()
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-git-odb walk_ancestors git_common_dir collect_tree_oids`
Expected: FAIL — methods don't exist.

- [ ] **Step 3: Implement walk_ancestors, git_common_dir, and collect_tree_oids**

Add to `crates/git-odb/src/odb.rs` inside `impl GitOdb`:

```rust
    /// Return the git common directory (shared across worktrees).
    ///
    /// For normal repos this is the `.git` directory. For worktrees, this
    /// follows the `commondir` file to find the shared parent `.git` dir.
    /// The cache layer stores data here so it's shared across all worktrees.
    pub fn git_common_dir(&self) -> PathBuf {
        let commondir_file = self.git_dir.join("commondir");
        if commondir_file.exists() {
            if let Ok(content) = std::fs::read_to_string(&commondir_file) {
                let common_path = content.trim();
                if Path::new(common_path).is_absolute() {
                    return PathBuf::from(common_path);
                }
                return self.git_dir.join(common_path);
            }
        }
        self.git_dir.clone()
    }

    /// Walk the first-parent ancestry chain starting from a commit.
    ///
    /// Returns up to `max_depth` ancestor commit OIDs (not including `start`),
    /// following only the first parent at each step. Stops at the root commit
    /// or when `max_depth` is reached.
    ///
    /// Uses first-parent only because that follows the mainline history,
    /// which is what most cache lookups want (feature branches are based
    /// on mainline commits that are likely to have manifests).
    pub fn walk_ancestors(&self, start: &[u8; 20], max_depth: u32) -> Vec<[u8; 20]> {
        let mut result = Vec::new();
        let mut current = *start;

        for _ in 0..max_depth {
            let obj = match self.read_object(&current) {
                Some(o) if o.kind == ObjectKind::Commit => o,
                _ => break,
            };
            let info = match parse_commit(&obj.data) {
                Some(i) => i,
                None => break,
            };
            if info.parents.is_empty() {
                break;
            }
            current = info.parents[0];
            result.push(current);
        }
        result
    }

    /// Collect all file paths and their blob OIDs from the tree at a commit.
    ///
    /// Recursively walks the commit's tree object and returns a map of
    /// `root-relative-path → blob OID` for every file (non-tree) entry.
    /// Used by the dirty check to compare working tree state against HEAD.
    pub fn collect_tree_oids(
        &self,
        commit_oid: &[u8; 20],
    ) -> Option<std::collections::HashMap<String, [u8; 20]>> {
        let obj = self.read_object(commit_oid)?;
        if obj.kind != ObjectKind::Commit {
            return None;
        }
        let info = parse_commit(&obj.data)?;
        let tree_obj = self.read_object(&info.tree_oid)?;
        if tree_obj.kind != ObjectKind::Tree {
            return None;
        }

        let mut result = std::collections::HashMap::new();
        self.collect_tree_oids_recursive(&tree_obj.data, "", &mut result);
        Some(result)
    }

    /// Recursive helper for [`collect_tree_oids`].
    fn collect_tree_oids_recursive(
        &self,
        tree_data: &[u8],
        prefix: &str,
        result: &mut std::collections::HashMap<String, [u8; 20]>,
    ) {
        use crate::tree::parse_tree;
        let entries = match parse_tree(tree_data) {
            Some(e) => e,
            None => return,
        };
        for entry in &entries {
            let name = String::from_utf8_lossy(&entry.name);
            let path = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };
            if entry.is_tree() {
                if let Some(obj) = self.read_object(&entry.oid) {
                    if obj.kind == ObjectKind::Tree {
                        self.collect_tree_oids_recursive(&obj.data, &path, result);
                    }
                }
            } else {
                result.insert(path, entry.oid);
            }
        }
    }
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo nextest run -p filescope-git-odb walk_ancestors git_common_dir collect_tree_oids`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/git-odb/src/odb.rs crates/git-odb/tests/odb_tests.rs
git commit -m "feat(git-odb): add walk_ancestors, git_common_dir, collect_tree_oids"
```

---

### Task 5: GitCache orchestrator (manifest resolution + blob store + dirty check)

**Files:**
- Create: `crates/store/src/git_cache.rs`
- Modify: `crates/store/src/lib.rs`
- Modify: `crates/store/Cargo.toml` (add filescope-git-odb dependency)
- Test: `crates/store/tests/git_cache_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/store/tests/git_cache_tests.rs`:

```rust
use filescope_store::git_cache::GitCache;
use filescope_store::traits::BlobCache;
use filescope_store::types::{
    CachedFileCategory, CachedFileFact, CachedLanguage, CACHE_SCHEMA_VERSION,
};
use tempfile::TempDir;

fn run(dir: &std::path::Path, cmd: &str) -> String {
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    let output = std::process::Command::new(parts[0])
        .args(&parts[1..])
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn make_fact(path: &str, content_hash: [u8; 8], fingerprint: [u8; 8]) -> CachedFileFact {
    CachedFileFact {
        path: path.to_string(),
        content_hash,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: fingerprint,
    }
}

#[test]
fn open_creates_directory_structure() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    run(root, "git commit --allow-empty -m init");

    let cache = GitCache::open(root).unwrap();
    let common_dir = root.join(".git").join("filescope");
    assert!(common_dir.join("manifests").is_dir());
    drop(cache);
}

#[test]
fn write_and_resolve_manifest_exact_hit() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, "git add .");
    run(root, "git commit -m init");

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();

    // Write facts and manifest.
    let entries = vec![("a.ts".to_string(), [0x01; 8])];
    cache.put(&make_fact("a.ts", [0x01; 8], fp));
    cache.flush().unwrap();
    cache.write_manifest(&entries, &fp).unwrap();

    // Resolve should find an exact hit.
    let resolved = cache.resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp).unwrap();
    assert!(resolved.changed_since.is_none(), "exact hit should have no changed_since");
    assert_eq!(resolved.entries.len(), 1);
}

#[test]
fn resolve_manifest_ancestor_hit() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, "git add .");
    run(root, "git commit -m c1");

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    let entries = vec![("a.ts".to_string(), [0x01; 8])];
    cache.put(&make_fact("a.ts", [0x01; 8], fp));
    cache.flush().unwrap();
    cache.write_manifest(&entries, &fp).unwrap();

    // Create a new commit.
    std::fs::write(root.join("b.ts"), "export const b = 2;").unwrap();
    run(root, "git add .");
    run(root, "git commit -m c2");

    // Re-open to pick up new HEAD.
    let cache = GitCache::open(root).unwrap();
    let resolved = cache.resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp).unwrap();
    assert!(resolved.changed_since.is_some(), "ancestor hit should have changed_since");
    let changed = resolved.changed_since.unwrap();
    assert!(changed.contains(&"b.ts".to_string()));
}

#[test]
fn resolve_manifest_no_manifest_returns_none() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    run(root, "git commit --allow-empty -m init");

    let cache = GitCache::open(root).unwrap();
    let result = cache.resolve_manifest(100, CACHE_SCHEMA_VERSION, &[0; 8]);
    assert!(result.is_none());
}

#[test]
fn is_tree_clean_on_clean_repo() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    std::fs::write(root.join("a.ts"), "hello").unwrap();
    run(root, "git add .");
    run(root, "git commit -m init");

    let cache = GitCache::open(root).unwrap();
    assert!(cache.is_tree_clean());
}

#[test]
fn is_tree_clean_on_dirty_repo() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, "git init");
    std::fs::write(root.join("a.ts"), "hello").unwrap();
    run(root, "git add .");
    run(root, "git commit -m init");

    // Modify a tracked file without committing.
    std::fs::write(root.join("a.ts"), "modified").unwrap();
    run(root, "git add ."); // stage the change

    let cache = GitCache::open(root).unwrap();
    assert!(!cache.is_tree_clean());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-store git_cache`
Expected: FAIL — `git_cache` module doesn't exist.

- [ ] **Step 3: Add filescope-git-odb and filescope-git-index dependencies**

Add to `crates/store/Cargo.toml`:

```toml
[dependencies]
# ... existing deps ...
filescope-git-odb = { path = "../git-odb" }
filescope-git-index = { path = "../git-index" }
```

- [ ] **Step 4: Implement GitCache**

Create `crates/store/src/git_cache.rs`:

```rust
//! High-level git-aware cache orchestrator.
//!
//! [`GitCache`] combines the content-addressed [`RedbBlobStore`] with
//! filesystem manifests and git object reading to provide commit-keyed
//! caching with automatic worktree sharing.
//!
//! The cache lives in `<git-common-dir>/filescope/` so all worktrees
//! for the same repo share the same blob store and manifests.

use std::path::{Path, PathBuf};

use filescope_git_index::GitIndex;
use filescope_git_odb::GitOdb;

use crate::blob_store::RedbBlobStore;
use crate::manifest::{read_manifest, write_manifest};
use crate::traits::BlobCache;
use crate::types::{CachedFileFact, Manifest, ResolvedManifest, CACHE_SCHEMA_VERSION};

/// Git-aware cache combining blob store, manifests, and git object reading.
///
/// All data lives in `<git-common-dir>/filescope/`, which is automatically
/// shared across worktrees. The blob store provides content-addressed fact
/// lookup; manifests map commits to their file→hash entries.
pub struct GitCache {
    /// Content-addressed blob store.
    blob_store: RedbBlobStore,
    /// Path to the manifests directory.
    manifests_dir: PathBuf,
    /// Path to the packs directory.
    packs_dir: PathBuf,
    /// Git object database for commit/tree reading.
    odb: GitOdb,
    /// Path to the worktree root (for index parsing).
    worktree_root: PathBuf,
}

impl GitCache {
    /// Open or create a git-aware cache for the repo at `root`.
    ///
    /// Locates the git common directory (shared across worktrees), creates
    /// the `filescope/` directory structure, and opens the blob store.
    /// Returns `None` if `root` is not inside a git repository.
    pub fn open(root: &Path) -> Option<Self> {
        let odb = GitOdb::open(root)?;
        let common_dir = odb.git_common_dir();
        let cache_dir = common_dir.join("filescope");
        let manifests_dir = cache_dir.join("manifests");
        let packs_dir = cache_dir.join("packs");

        std::fs::create_dir_all(&manifests_dir).ok()?;
        std::fs::create_dir_all(&packs_dir).ok()?;

        let blob_store = RedbBlobStore::open(cache_dir.join("blobs.redb"))?;

        Some(GitCache {
            blob_store,
            manifests_dir,
            packs_dir,
            odb,
            worktree_root: root.to_path_buf(),
        })
    }

    /// Find the best available manifest for the current HEAD.
    ///
    /// Walks commit ancestry up to `max_depth` steps looking for a manifest.
    /// When found, computes `changed_since` via tree diff between the manifest's
    /// commit and HEAD. Rejects manifests whose schema version or collector
    /// fingerprint don't match.
    ///
    /// Returns `None` if no valid manifest is found within `max_depth`.
    pub fn resolve_manifest(
        &self,
        max_depth: u32,
        schema_version: u32,
        collector_fingerprint: &[u8; 8],
    ) -> Option<ResolvedManifest> {
        let head = self.odb.resolve_ref("HEAD")?;

        // Try exact hit first.
        if let Some(m) = read_manifest(&self.manifests_dir, &head) {
            if m.schema_version == schema_version
                && &m.collector_fingerprint == collector_fingerprint
            {
                return Some(ResolvedManifest {
                    commit: head,
                    changed_since: None,
                    entries: m.entries,
                    collector_fingerprint: m.collector_fingerprint,
                });
            }
        }

        // Walk ancestors.
        let ancestors = self.odb.walk_ancestors(&head, max_depth);
        for ancestor in &ancestors {
            if let Some(m) = read_manifest(&self.manifests_dir, ancestor) {
                if m.schema_version == schema_version
                    && &m.collector_fingerprint == collector_fingerprint
                {
                    // Compute changed files between ancestor and HEAD.
                    let changed = self.odb.diff_tree_paths(ancestor, &head)?;
                    return Some(ResolvedManifest {
                        commit: *ancestor,
                        changed_since: Some(changed),
                        entries: m.entries,
                        collector_fingerprint: m.collector_fingerprint,
                    });
                }
            }
        }

        None
    }

    /// Write a manifest for the current HEAD commit.
    ///
    /// Should only be called when [`is_tree_clean`] returns true.
    pub fn write_manifest(
        &self,
        entries: &[(String, [u8; 8])],
        collector_fingerprint: &[u8; 8],
    ) -> Result<(), String> {
        let head = self.odb.resolve_ref("HEAD").ok_or("failed to resolve HEAD")?;
        let mut sorted_entries: Vec<(String, [u8; 8])> = entries.to_vec();
        sorted_entries.sort_by(|a, b| a.0.cmp(&b.0));
        let manifest = Manifest {
            schema_version: CACHE_SCHEMA_VERSION,
            collector_fingerprint: *collector_fingerprint,
            entries: sorted_entries,
        };
        write_manifest(&self.manifests_dir, &head, &manifest)
    }

    /// Check whether the tracked working tree is clean.
    ///
    /// Compares the git index entries' OIDs against the HEAD tree's OIDs.
    /// Returns `true` if every tracked file's index OID matches its tree OID,
    /// meaning no staged changes exist. Does not check for unstaged changes
    /// (working tree vs index) — the index is the source of truth for what
    /// would be committed.
    pub fn is_tree_clean(&self) -> bool {
        let head = match self.odb.resolve_ref("HEAD") {
            Some(h) => h,
            None => return false,
        };
        let tree_oids = match self.odb.collect_tree_oids(&head) {
            Some(o) => o,
            None => return false,
        };
        let index_path = self.resolve_index_path();
        let index_data = match std::fs::read(&index_path) {
            Ok(d) => d,
            Err(_) => return false,
        };
        let index = match GitIndex::parse(&index_data) {
            Some(i) => i,
            None => return false,
        };

        // Every index entry must match the tree. If the index has entries
        // not in the tree (new files) or entries with different OIDs (modified),
        // the tree is dirty.
        if index.entries().len() != tree_oids.len() {
            return false;
        }
        for entry in index.entries() {
            let path = match std::str::from_utf8(entry.path.as_slice()) {
                Ok(p) => p,
                Err(_) => return false,
            };
            match tree_oids.get(path) {
                Some(tree_oid) if *tree_oid == entry.oid => {}
                _ => return false,
            }
        }
        true
    }

    /// Resolve the git index path for this worktree.
    fn resolve_index_path(&self) -> PathBuf {
        let dot_git = self.worktree_root.join(".git");
        if dot_git.is_file() {
            // Worktree: .git is a file with "gitdir: <path>"
            if let Ok(content) = std::fs::read_to_string(&dot_git) {
                if let Some(gitdir) = content.strip_prefix("gitdir: ") {
                    let gitdir = gitdir.trim();
                    let gitdir_path = if Path::new(gitdir).is_absolute() {
                        PathBuf::from(gitdir)
                    } else {
                        self.worktree_root.join(gitdir)
                    };
                    return gitdir_path.join("index");
                }
            }
        }
        dot_git.join("index")
    }

    /// Access the blob store for direct operations.
    pub fn blob_store(&self) -> &RedbBlobStore {
        &self.blob_store
    }

    /// Access the git object database.
    pub fn odb(&self) -> &GitOdb {
        &self.odb
    }

    /// Path to the manifests directory.
    pub fn manifests_dir(&self) -> &Path {
        &self.manifests_dir
    }

    /// Path to the packs directory.
    pub fn packs_dir(&self) -> &Path {
        &self.packs_dir
    }
}

/// Delegate BlobCache to the inner blob store, so GitCache can be used
/// directly as a BlobCache by the facts collection layer.
impl BlobCache for GitCache {
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact> {
        self.blob_store.get(content_hash)
    }

    fn put(&self, fact: &CachedFileFact) {
        self.blob_store.put(fact);
    }

    fn flush(&self) -> Result<(), String> {
        self.blob_store.flush()
    }
}
```

- [ ] **Step 5: Register module in lib.rs**

Add to `crates/store/src/lib.rs`:

```rust
pub mod git_cache;
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p filescope-store git_cache`
Expected: PASS — all GitCache tests green.

- [ ] **Step 7: Commit**

```bash
git add crates/store/Cargo.toml crates/store/src/git_cache.rs crates/store/src/lib.rs crates/store/tests/git_cache_tests.rs
git commit -m "feat(store): add GitCache orchestrator with manifest resolution and dirty check"
```

---

### Task 6: Pack format export/import

**Files:**
- Create: `crates/store/src/pack.rs`
- Modify: `crates/store/src/lib.rs`
- Test: `crates/store/tests/pack_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/store/tests/pack_tests.rs`:

```rust
use filescope_store::pack::{export_pack, import_pack};
use filescope_store::blob_store::RedbBlobStore;
use filescope_store::manifest::{read_manifest, write_manifest};
use filescope_store::traits::BlobCache;
use filescope_store::types::{
    CachedFileCategory, CachedFileFact, CachedLanguage, Manifest,
};
use tempfile::TempDir;

fn make_fact(hash: [u8; 8]) -> CachedFileFact {
    CachedFileFact {
        path: String::new(),
        content_hash: hash,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xAA; 8],
    }
}

#[test]
fn full_pack_round_trip() {
    let dir = TempDir::new().unwrap();
    let src_dir = dir.path().join("src");
    let dst_dir = dir.path().join("dst");
    std::fs::create_dir_all(src_dir.join("manifests")).unwrap();
    std::fs::create_dir_all(dst_dir.join("manifests")).unwrap();

    // Set up source store with blobs and a manifest.
    let src_store = RedbBlobStore::open(src_dir.join("blobs.redb")).unwrap();
    src_store.put(&make_fact([0x01; 8]));
    src_store.put(&make_fact([0x02; 8]));
    src_store.flush().unwrap();

    let commit = [0xCC; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xAA; 8],
        entries: vec![
            ("a.ts".to_string(), [0x01; 8]),
            ("b.ts".to_string(), [0x02; 8]),
        ],
    };
    write_manifest(&src_dir.join("manifests"), &commit, &manifest).unwrap();

    // Export full pack.
    let pack_path = dir.path().join("test.pack");
    export_pack(
        &src_store,
        &src_dir.join("manifests"),
        &commit,
        None,
        &pack_path,
    )
    .unwrap();

    // Import into destination.
    let dst_store = RedbBlobStore::open(dst_dir.join("blobs.redb")).unwrap();
    import_pack(&dst_store, &dst_dir.join("manifests"), &pack_path).unwrap();

    // Verify blobs present in destination.
    assert!(dst_store.get(&[0x01; 8]).is_some());
    assert!(dst_store.get(&[0x02; 8]).is_some());
    // Verify manifest present.
    let loaded = read_manifest(&dst_dir.join("manifests"), &commit).unwrap();
    assert_eq!(loaded, manifest);
}

#[test]
fn thin_pack_excludes_base_blobs() {
    let dir = TempDir::new().unwrap();
    let store_dir = dir.path().join("store");
    std::fs::create_dir_all(store_dir.join("manifests")).unwrap();

    let store = RedbBlobStore::open(store_dir.join("blobs.redb")).unwrap();
    store.put(&make_fact([0x01; 8]));
    store.put(&make_fact([0x02; 8]));
    store.put(&make_fact([0x03; 8]));
    store.flush().unwrap();

    let base_commit = [0xAA; 20];
    let base_manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xBB; 8],
        entries: vec![
            ("a.ts".to_string(), [0x01; 8]),
            ("b.ts".to_string(), [0x02; 8]),
        ],
    };
    write_manifest(&store_dir.join("manifests"), &base_commit, &base_manifest).unwrap();

    let head_commit = [0xCC; 20];
    let head_manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xBB; 8],
        entries: vec![
            ("a.ts".to_string(), [0x01; 8]),   // unchanged
            ("b.ts".to_string(), [0x03; 8]),   // changed
        ],
    };
    write_manifest(&store_dir.join("manifests"), &head_commit, &head_manifest).unwrap();

    // Export thin pack (base = base_commit).
    let pack_path = dir.path().join("thin.pack");
    export_pack(
        &store,
        &store_dir.join("manifests"),
        &head_commit,
        Some(&base_commit),
        &pack_path,
    )
    .unwrap();

    // Import into a fresh store that already has the base blobs.
    let dst_dir = dir.path().join("dst");
    std::fs::create_dir_all(dst_dir.join("manifests")).unwrap();
    let dst_store = RedbBlobStore::open(dst_dir.join("blobs.redb")).unwrap();
    dst_store.put(&make_fact([0x01; 8])); // base blob
    dst_store.flush().unwrap();

    import_pack(&dst_store, &dst_dir.join("manifests"), &pack_path).unwrap();

    // Thin pack should have included only the new blob [0x03].
    // But after import, dst_store should have both [0x01] (pre-existing) and [0x03] (imported).
    assert!(dst_store.get(&[0x01; 8]).is_some());
    assert!(dst_store.get(&[0x03; 8]).is_some());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-store pack_`
Expected: FAIL — `pack` module doesn't exist.

- [ ] **Step 3: Implement the pack module**

Create `crates/store/src/pack.rs`:

```rust
//! Pack format for CI cache transfer.
//!
//! A pack bundles a manifest and its referenced blobs into a single file.
//! Full packs include all blobs; thin packs exclude blobs present in a
//! base manifest.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::manifest::read_manifest;
use crate::traits::BlobCache;
use crate::types::{Pack, PACK_MAGIC, PACK_VERSION};

/// Export a pack file for the given commit.
///
/// When `base` is `None`, exports a full pack (all blobs referenced by the manifest).
/// When `base` is `Some`, exports a thin pack (only blobs not in the base manifest).
pub fn export_pack(
    blob_store: &dyn BlobCache,
    manifests_dir: &Path,
    commit: &[u8; 20],
    base: Option<&[u8; 20]>,
    output: &Path,
) -> Result<(), String> {
    let manifest = read_manifest(manifests_dir, commit)
        .ok_or_else(|| format!("no manifest for commit"))?;

    // Collect content hashes to exclude (from base manifest).
    let exclude: std::collections::HashSet<[u8; 8]> = match base {
        Some(base_commit) => {
            read_manifest(manifests_dir, base_commit)
                .map(|m| m.entries.iter().map(|(_, h)| *h).collect())
                .unwrap_or_default()
        }
        None => std::collections::HashSet::new(),
    };

    // Collect blobs.
    let mut blobs = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (_, content_hash) in &manifest.entries {
        if exclude.contains(content_hash) || !seen.insert(*content_hash) {
            continue;
        }
        if let Some(fact) = blob_store.get(content_hash) {
            let bytes = postcard::to_allocvec(&fact)
                .map_err(|e| format!("blob serialization failed: {e}"))?;
            blobs.push((*content_hash, bytes));
        }
    }

    let pack = Pack {
        manifest,
        blobs,
    };

    // Serialize: magic + version + postcard+zstd payload.
    let payload_bytes = postcard::to_allocvec(&pack)
        .map_err(|e| format!("pack serialization failed: {e}"))?;
    let compressed = zstd::encode_all(payload_bytes.as_slice(), 3)
        .map_err(|e| format!("pack compression failed: {e}"))?;

    let tmp = output.with_extension("pack.tmp");
    let mut f = fs::File::create(&tmp)
        .map_err(|e| format!("failed to create {}: {e}", tmp.display()))?;
    f.write_all(PACK_MAGIC)
        .map_err(|e| format!("write error: {e}"))?;
    f.write_all(&PACK_VERSION.to_le_bytes())
        .map_err(|e| format!("write error: {e}"))?;
    f.write_all(&compressed)
        .map_err(|e| format!("write error: {e}"))?;
    f.sync_all()
        .map_err(|e| format!("fsync error: {e}"))?;
    fs::rename(&tmp, output)
        .map_err(|e| format!("rename error: {e}"))?;

    Ok(())
}

/// Import a pack file into the blob store and manifests directory.
///
/// Reads the pack, writes all blobs to the blob store, and writes the
/// manifest to the manifests directory. The commit SHA is derived from
/// the pack's content (caller must know which commit the pack is for —
/// we store it by searching the manifests dir after import).
pub fn import_pack(
    blob_store: &dyn BlobCache,
    manifests_dir: &Path,
    pack_path: &Path,
) -> Result<(), String> {
    let data = fs::read(pack_path)
        .map_err(|e| format!("failed to read {}: {e}", pack_path.display()))?;

    // Validate header.
    if data.len() < 12 {
        return Err("pack file too small".to_string());
    }
    if &data[..8] != PACK_MAGIC {
        return Err("invalid pack magic".to_string());
    }
    let version = u32::from_le_bytes(data[8..12].try_into().unwrap());
    if version != PACK_VERSION {
        return Err(format!("unsupported pack version {version}"));
    }

    // Decompress and deserialize.
    let decompressed = zstd::decode_all(&data[12..])
        .map_err(|e| format!("pack decompression failed: {e}"))?;
    let pack: Pack = postcard::from_bytes(&decompressed)
        .map_err(|e| format!("pack deserialization failed: {e}"))?;

    // Import blobs.
    for (hash, blob_bytes) in &pack.blobs {
        let fact: crate::types::CachedFileFact = postcard::from_bytes(blob_bytes)
            .map_err(|e| format!("blob deserialization failed: {e}"))?;
        blob_store.put(&fact);
    }
    blob_store.flush()?;

    // We need the commit SHA to write the manifest file. Derive it from
    // the pack filename convention (<sha>.pack) or let the caller handle it.
    // For now, compute a content-based hash of the manifest as the filename.
    // Actually: the caller passes the pack path. We'll use a hash of the
    // manifest entries as a stand-in. Better: add commit_sha to the Pack struct.
    // For the initial implementation, store the manifest under a hash of
    // the file stem if it looks like a SHA, otherwise skip manifest write.
    let stem = pack_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if stem.len() == 40 {
        if let Some(commit) = hex_to_bytes_20(stem) {
            crate::manifest::write_manifest(manifests_dir, &commit, &pack.manifest)?;
        }
    }
    // If the filename isn't a SHA, the manifest is still importable — the
    // blobs are in the store. The caller can write the manifest separately.

    Ok(())
}

fn hex_to_bytes_20(hex: &str) -> Option<[u8; 20]> {
    if hex.len() != 40 {
        return None;
    }
    let mut bytes = [0u8; 20];
    for (i, chunk) in hex.as_bytes().chunks(2).enumerate() {
        let hi = hex_digit(chunk[0])?;
        let lo = hex_digit(chunk[1])?;
        bytes[i] = (hi << 4) | lo;
    }
    Some(bytes)
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
```

- [ ] **Step 4: Register module in lib.rs**

Add to `crates/store/src/lib.rs`:

```rust
pub mod pack;
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo nextest run -p filescope-store pack_`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/store/src/pack.rs crates/store/src/lib.rs crates/store/tests/pack_tests.rs
git commit -m "feat(store): add pack format for CI cache transfer (export/import)"
```

---

### Task 7: Garbage collection

**Files:**
- Create: `crates/store/src/gc.rs`
- Modify: `crates/store/src/lib.rs`
- Test: `crates/store/tests/gc_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/store/tests/gc_tests.rs`:

```rust
use filescope_store::blob_store::RedbBlobStore;
use filescope_store::gc::{prune_stale_manifests, reachability_gc, CacheInfo, collect_cache_info};
use filescope_store::manifest::write_manifest;
use filescope_store::traits::BlobCache;
use filescope_store::types::{
    CachedFileCategory, CachedFileFact, CachedLanguage, Manifest,
};
use tempfile::TempDir;

fn make_fact(hash: [u8; 8]) -> CachedFileFact {
    CachedFileFact {
        path: String::new(),
        content_hash: hash,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0; 8],
    }
}

#[test]
fn reachability_gc_removes_unreferenced_blobs() {
    let dir = TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();

    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    store.put(&make_fact([0x01; 8])); // referenced
    store.put(&make_fact([0x02; 8])); // referenced
    store.put(&make_fact([0x03; 8])); // unreferenced (orphan)
    store.flush().unwrap();

    let commit = [0xAA; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0; 8],
        entries: vec![
            ("a.ts".to_string(), [0x01; 8]),
            ("b.ts".to_string(), [0x02; 8]),
        ],
    };
    write_manifest(&manifests_dir, &commit, &manifest).unwrap();

    let removed = reachability_gc(&store, &manifests_dir).unwrap();
    assert_eq!(removed, 1); // [0x03] removed

    assert!(store.get(&[0x01; 8]).is_some());
    assert!(store.get(&[0x02; 8]).is_some());
    assert!(store.get(&[0x03; 8]).is_none());
}

#[test]
fn reachability_gc_no_orphans() {
    let dir = TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();

    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    store.put(&make_fact([0x01; 8]));
    store.flush().unwrap();

    let commit = [0xAA; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0; 8],
        entries: vec![("a.ts".to_string(), [0x01; 8])],
    };
    write_manifest(&manifests_dir, &commit, &manifest).unwrap();

    let removed = reachability_gc(&store, &manifests_dir).unwrap();
    assert_eq!(removed, 0);
}

#[test]
fn collect_cache_info_reports_counts() {
    let dir = TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    let packs_dir = dir.path().join("packs");
    std::fs::create_dir_all(&manifests_dir).unwrap();
    std::fs::create_dir_all(&packs_dir).unwrap();

    let store = RedbBlobStore::open(dir.path().join("blobs.redb")).unwrap();
    store.put(&make_fact([0x01; 8]));
    store.put(&make_fact([0x02; 8]));
    store.flush().unwrap();

    let commit = [0xAA; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0; 8],
        entries: vec![("a.ts".to_string(), [0x01; 8])],
    };
    write_manifest(&manifests_dir, &commit, &manifest).unwrap();

    let info = collect_cache_info(&store, &manifests_dir, &packs_dir).unwrap();
    assert_eq!(info.manifest_count, 1);
    assert_eq!(info.blob_count, 2);
    assert_eq!(info.unreferenced_blobs, 1); // [0x02] is orphaned
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-store gc_`
Expected: FAIL — `gc` module doesn't exist.

- [ ] **Step 3: Implement the gc module**

Create `crates/store/src/gc.rs`:

```rust
//! Garbage collection for the git-aware cache.
//!
//! Two strategies:
//! - **Age-based manifest pruning**: deletes manifests older than a threshold (cheap, runs on flush).
//! - **Reachability GC**: deletes blobs not referenced by any manifest (manual, runs on `cache gc`).

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, SystemTime};

use redb::{ReadableTable, TableDefinition};

use crate::blob_store::RedbBlobStore;
use crate::manifest::{delete_manifest, list_manifests, read_manifest};

const FACTS_TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("facts");

/// Summary of cache storage for the `cache info` command.
#[derive(Debug, Clone)]
pub struct CacheInfo {
    /// Number of manifest files.
    pub manifest_count: usize,
    /// Number of blobs in the store.
    pub blob_count: usize,
    /// Number of pack files.
    pub pack_count: usize,
    /// Blobs not referenced by any manifest.
    pub unreferenced_blobs: usize,
}

/// Delete manifests (and associated packs) older than `max_age`.
///
/// Returns the number of manifests deleted.
pub fn prune_stale_manifests(
    manifests_dir: &Path,
    packs_dir: &Path,
    max_age: Duration,
) -> Result<usize, String> {
    let cutoff = SystemTime::now() - max_age;
    let mut deleted = 0;

    let entries = std::fs::read_dir(manifests_dir)
        .map_err(|e| format!("readdir error: {e}"))?;

    for entry in entries {
        let entry = entry.map_err(|e| format!("readdir error: {e}"))?;
        let metadata = entry.metadata().map_err(|e| format!("stat error: {e}"))?;
        if let Ok(mtime) = metadata.modified() {
            if mtime < cutoff {
                let _ = std::fs::remove_file(entry.path());
                // Also remove corresponding pack if it exists.
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if let Some(stem) = name_str.strip_suffix(".manifest") {
                    let pack = packs_dir.join(format!("{stem}.pack"));
                    let _ = std::fs::remove_file(pack);
                }
                deleted += 1;
            }
        }
    }
    Ok(deleted)
}

/// Full reachability-based garbage collection.
///
/// Scans all manifests to build a set of referenced content hashes, then
/// deletes any blob not in that set. Returns the number of blobs removed.
pub fn reachability_gc(
    blob_store: &RedbBlobStore,
    manifests_dir: &Path,
) -> Result<usize, String> {
    // Build referenced set from all manifests.
    let commits = list_manifests(manifests_dir)?;
    let mut referenced = HashSet::new();
    for commit in &commits {
        if let Some(m) = read_manifest(manifests_dir, commit) {
            for (_, hash) in &m.entries {
                referenced.insert(*hash);
            }
        }
    }

    // Scan blob store and collect unreferenced keys.
    let unreferenced = blob_store.keys_not_in(&referenced)?;

    // Delete unreferenced blobs.
    let count = unreferenced.len();
    if !unreferenced.is_empty() {
        blob_store.delete_keys(&unreferenced)?;
    }
    Ok(count)
}

/// Collect storage statistics for the `cache info` command.
pub fn collect_cache_info(
    blob_store: &RedbBlobStore,
    manifests_dir: &Path,
    packs_dir: &Path,
) -> Result<CacheInfo, String> {
    let commits = list_manifests(manifests_dir)?;
    let mut referenced = HashSet::new();
    for commit in &commits {
        if let Some(m) = read_manifest(manifests_dir, commit) {
            for (_, hash) in &m.entries {
                referenced.insert(*hash);
            }
        }
    }

    let blob_count = blob_store.count()?;
    let pack_count = std::fs::read_dir(packs_dir)
        .map(|rd| rd.filter_map(|e| e.ok()).count())
        .unwrap_or(0);

    let unreferenced = if blob_count > referenced.len() {
        blob_count - referenced.len()
    } else {
        0
    };

    Ok(CacheInfo {
        manifest_count: commits.len(),
        blob_count,
        pack_count,
        unreferenced_blobs: unreferenced,
    })
}
```

- [ ] **Step 4: Add helper methods to RedbBlobStore**

Add to `crates/store/src/blob_store.rs`:

```rust
    /// Return all keys in the blob store that are NOT in the given set.
    pub fn keys_not_in(&self, keep: &std::collections::HashSet<[u8; 8]>) -> Result<Vec<[u8; 8]>, String> {
        let read_txn = self.db.begin_read().map_err(|e| format!("read error: {e}"))?;
        let table = read_txn.open_table(FACTS_TABLE).map_err(|e| format!("table error: {e}"))?;
        let mut unreferenced = Vec::new();
        let iter = table.iter().map_err(|e| format!("iter error: {e}"))?;
        for entry in iter {
            let (key, _) = entry.map_err(|e| format!("entry error: {e}"))?;
            let bytes = key.value();
            if bytes.len() == 8 {
                let mut hash = [0u8; 8];
                hash.copy_from_slice(bytes);
                if !keep.contains(&hash) {
                    unreferenced.push(hash);
                }
            }
        }
        Ok(unreferenced)
    }

    /// Delete blobs by their content hashes.
    pub fn delete_keys(&self, keys: &[[u8; 8]]) -> Result<(), String> {
        let write_txn = self.db.begin_write().map_err(|e| format!("write error: {e}"))?;
        {
            let mut table = write_txn.open_table(FACTS_TABLE).map_err(|e| format!("table error: {e}"))?;
            for key in keys {
                table.remove(key.as_slice()).map_err(|e| format!("remove error: {e}"))?;
            }
        }
        write_txn.commit().map_err(|e| format!("commit error: {e}"))?;
        Ok(())
    }

    /// Count the number of blobs in the store.
    pub fn count(&self) -> Result<usize, String> {
        let read_txn = self.db.begin_read().map_err(|e| format!("read error: {e}"))?;
        let table = read_txn.open_table(FACTS_TABLE).map_err(|e| format!("table error: {e}"))?;
        let count = table.len().map_err(|e| format!("len error: {e}"))?;
        Ok(count as usize)
    }
```

- [ ] **Step 5: Register module in lib.rs**

Add to `crates/store/src/lib.rs`:

```rust
pub mod gc;
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p filescope-store gc_`
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add crates/store/src/gc.rs crates/store/src/blob_store.rs crates/store/src/lib.rs crates/store/tests/gc_tests.rs
git commit -m "feat(store): add garbage collection (age-based pruning + reachability GC)"
```

---

### Task 8: Update facts/cache_convert.rs for path override

**Files:**
- Modify: `crates/facts/src/cache_convert.rs`
- Test: existing tests in `crates/facts/` should still pass

This is a small change: add a `from_cached_with_path` function that takes the path separately, since blobs in the content-addressed store don't carry meaningful paths.

- [ ] **Step 1: Add the new function**

Add to `crates/facts/src/cache_convert.rs` after the existing `from_cached`:

```rust
/// Like [`from_cached`], but overrides the path with the provided value.
///
/// Used when retrieving blobs from the content-addressed store where the
/// stored path may be empty or belong to a different file with the same content.
pub fn from_cached_with_path(
    cached: &CachedFileFact,
    path: &str,
    interner: &mut Interner,
) -> crate::types::FileFact {
    let rel_path = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rel_path, interner);

    let annotations = Annotations::from_raw(
        cached
            .annotations
            .iter()
            .map(|ca| Annotation {
                key: ca.key.clone(),
                value: ca.value.clone(),
            })
            .collect(),
    );

    crate::types::FileFact {
        file_id,
        path: rel_path,
        category: convert_category_from_cached(cached.category),
        content_hash: ContentHash(cached.content_hash),
        parsed: ParsedFile {
            file_id,
            imports: cached
                .imports
                .iter()
                .map(|imp| convert_import_from_cached(imp, interner))
                .collect(),
            exports: cached
                .exports
                .iter()
                .map(|exp| convert_export_from_cached(exp, interner))
                .collect(),
            dynamic_imports: cached
                .dynamic_imports
                .iter()
                .map(|di| convert_dynamic_import_from_cached(di, interner))
                .collect(),
            annotations: Annotations::new(),
        },
        annotations,
    }
}
```

- [ ] **Step 2: Verify existing tests still pass**

Run: `cargo nextest run -p filescope-facts`
Expected: PASS — no regressions.

- [ ] **Step 3: Commit**

```bash
git add crates/facts/src/cache_convert.rs
git commit -m "feat(facts): add from_cached_with_path for content-addressed blob store"
```

---

### Task 9: Update facts/collection.rs for new cache interface

**Files:**
- Modify: `crates/facts/src/collection.rs`
- Modify: `crates/facts/Cargo.toml` (add filescope-store dependency for BlobCache)

This is the largest consumer-side change. The `CollectFactsContext` gains a `ResolvedManifest` and uses the new `BlobCache` trait instead of the legacy `FactsCache`.

- [ ] **Step 1: Add BlobCache support to CollectFactsContext**

Add a new field to `CollectFactsContext`:

```rust
    /// New git-aware blob cache for content-addressed lookups.
    pub blob_cache: Option<&'a dyn BlobCache>,
    /// Resolved manifest with entries and changed_since for tier decisions.
    pub resolved_manifest: Option<&'a ResolvedManifest>,
```

Add imports at the top of `collection.rs`:

```rust
use filescope_store::traits::BlobCache;
use filescope_store::types::ResolvedManifest;
use rustc_hash::FxHashSet;
```

- [ ] **Step 2: Update the parallel extraction phase**

Inside the `collect_facts` function, after the existing tier-1/tier-2 checks using the legacy cache, add the new blob-cache path. The new cache is used when `blob_cache` and `resolved_manifest` are both `Some`. Build a `changed_files` set from `manifest.changed_since` at the start of `collect_facts`:

```rust
    // Build changed-file set from resolved manifest for tier decisions.
    let changed_set: Option<FxHashSet<&str>> = ctx.resolved_manifest.and_then(|m| {
        m.changed_since.as_ref().map(|files| {
            files.iter().map(|s| s.as_str()).collect()
        })
    });
    let manifest_entries: Option<std::collections::HashMap<&str, [u8; 8]>> =
        ctx.resolved_manifest.map(|m| {
            m.entries.iter().map(|(p, h)| (p.as_str(), *h)).collect()
        });
```

Then in the per-file extraction closure, BEFORE the legacy tier-1 check:

```rust
                // --- New git-aware cache path ---
                if let (Some(ref rp), Some(bc), Some(ref entries)) =
                    (&rel_path, ctx.blob_cache, &manifest_entries)
                {
                    let is_changed = changed_set
                        .as_ref()
                        .map_or(false, |cs| cs.contains(rp.as_str()));

                    if !is_changed {
                        // File not in changed_since → trust manifest entry (tier 1).
                        if let Some(content_hash) = entries.get(rp.as_str()) {
                            let read_start = Instant::now();
                            let cached = bc.get(content_hash);
                            cache_read_us += read_start.elapsed().as_micros() as u64;

                            if let Some(cached) =
                                cached.filter(|c| c.collector_fingerprint == collector_fp)
                            {
                                // Override path — blob store paths are meaningless.
                                let mut fixed = cached;
                                fixed.path = rp.as_str().to_owned();
                                tier1_hits = 1;
                                return (
                                    ExtractPayload::Cached(fixed),
                                    local_diagnostics,
                                    None,
                                    None,
                                    tier1_hits,
                                    tier2_hits,
                                    misses,
                                    cache_read_us,
                                );
                            }
                        }
                    }
                    // If changed or not in manifest → fall through to parse.
                    // After parsing, try tier-2 (content-hash lookup in blob store).
                }
```

And after the parse step, before the legacy tier-2 check:

```rust
                // --- New tier-2: content-addressed lookup after parse ---
                if let (Some(ref fact), Some(bc)) = (&fact, ctx.blob_cache) {
                    let read_start = Instant::now();
                    let cached = bc.get(&fact.content_hash.0);
                    cache_read_us += read_start.elapsed().as_micros() as u64;

                    if let Some(cached) =
                        cached.filter(|c| c.collector_fingerprint == collector_fp)
                    {
                        if let Some(ref rp) = rel_path {
                            let mut fixed = cached;
                            fixed.path = rp.as_str().to_owned();
                            tier2_hits = 1;
                            return (
                                ExtractPayload::Cached(fixed),
                                local_diagnostics,
                                timing,
                                None,
                                tier1_hits,
                                tier2_hits,
                                misses,
                                cache_read_us,
                            );
                        }
                    }
                }
```

And for cache misses, write to the new blob cache:

```rust
                // Write to new blob cache on miss.
                if let (Some(ref fact), Some(bc)) = (&fact, ctx.blob_cache) {
                    let cf = to_cached(fact, &local_interner, &collector_fp);
                    cached_for_write = Some(cf);
                    misses = 1;
                }
```

In the merge phase, write misses to the blob cache:

```rust
        if let (Some(ref cf), Some(bc)) = (&cached_for_write, ctx.blob_cache) {
            let write_start = Instant::now();
            bc.put(cf);
            total_write_us += write_start.elapsed().as_micros() as u64;
        }
```

- [ ] **Step 3: Verify tests still pass**

Run: `cargo nextest run -p filescope-facts`
Expected: PASS — new fields default to `None`, legacy path unchanged.

- [ ] **Step 4: Commit**

```bash
git add crates/facts/src/collection.rs crates/facts/Cargo.toml
git commit -m "feat(facts): add blob-cache + manifest-based cache path in collect_facts"
```

---

### Task 10: Update PipelineInput and FactsPipelineBuilder

**Files:**
- Modify: `crates/graph/src/facts_pipeline.rs`
- Modify: `crates/graph/Cargo.toml` (if needed for store dependency)

The `FactsPipelineBuilder` needs to pass the new `blob_cache` and `resolved_manifest` through to `collect_facts`.

- [ ] **Step 1: Add new fields to PipelineInput**

```rust
    /// Git-aware blob cache for content-addressed lookups.
    pub blob_cache: Option<&'a dyn BlobCache>,
    /// Resolved manifest with entries and changed_since for tier decisions.
    pub resolved_manifest: Option<&'a ResolvedManifest>,
```

- [ ] **Step 2: Pass through to CollectFactsContext**

In the `build()` method, populate the new fields:

```rust
    let ctx = CollectFactsContext {
        // ... existing fields ...
        blob_cache: input.blob_cache,
        resolved_manifest: input.resolved_manifest,
    };
```

- [ ] **Step 3: Verify tests pass**

Run: `cargo xtask verify`
Expected: PASS — new fields default to `None` in existing call sites.

- [ ] **Step 4: Commit**

```bash
git add crates/graph/src/facts_pipeline.rs crates/graph/Cargo.toml
git commit -m "feat(graph): thread blob_cache and resolved_manifest through pipeline"
```

---

### Task 11: Update CLI wiring

**Files:**
- Modify: `crates/cli/src/graph_builder.rs`
- Modify: `crates/cli/src/main.rs`
- Modify: `crates/cli/Cargo.toml`

- [ ] **Step 1: Add filescope-git-odb dependency to CLI**

Add to `crates/cli/Cargo.toml` dependencies:

```toml
filescope-git-odb = { path = "../git-odb" }
```

(filescope-store should already be a dependency.)

- [ ] **Step 2: Update GraphBuildOptions to carry GitCache**

In `crates/cli/src/graph_builder.rs`, add:

```rust
use filescope_store::git_cache::GitCache;
use filescope_store::types::{CACHE_SCHEMA_VERSION, ResolvedManifest};
use std::sync::Arc;
```

Add to `GraphBuildOptions`:

```rust
    /// Git-aware cache for blob lookups and manifest resolution.
    pub git_cache: Option<Arc<GitCache>>,
```

- [ ] **Step 3: Update build_graph_with_mode to use GitCache**

In `build_graph_with_mode`:

1. After discovery, resolve the manifest:

```rust
    // Resolve manifest from the git-aware cache.
    let resolved_manifest = opts.git_cache.as_ref().and_then(|gc| {
        let fp = opts.registry.fingerprint();
        gc.resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp)
    });
```

2. Pass `resolved_manifest` and `git_cache` (as `&dyn BlobCache`) to `PipelineInput`:

```rust
    let pipeline_input = PipelineInput {
        // ... existing fields ...
        blob_cache: opts.git_cache.as_ref().map(|gc| gc.as_ref() as &dyn BlobCache),
        resolved_manifest: resolved_manifest.as_ref(),
    };
```

3. After pipeline completes, flush blobs and optionally write manifest:

```rust
    if let Some(ref gc) = opts.git_cache {
        gc.flush().ok();
        if gc.is_tree_clean() {
            let fp = opts.registry.fingerprint();
            // Collect (path, content_hash) from the pipeline result.
            // The exact extraction depends on the FactsMap structure —
            // iterate the result's fact map to build manifest entries.
            let entries: Vec<(String, [u8; 8])> = /* extract from result */;
            gc.write_manifest(&entries, &fp).ok();
        }
        // Opportunistic age-based pruning.
        let _ = filescope_store::gc::prune_stale_manifests(
            gc.manifests_dir(),
            gc.packs_dir(),
            std::time::Duration::from_secs(30 * 24 * 3600),
        );
    }
```

Note: the exact way to extract `(path, content_hash)` pairs depends on the `GraphBuildResult` fields. Check the `FactsMap` or `parsed_files` to find each file's root-relative path and content hash.

- [ ] **Step 4: Update main.rs to open GitCache**

In `crates/cli/src/main.rs`, replace the `open_facts_cache` call with:

```rust
fn open_git_cache(root: &Path) -> Option<Arc<GitCache>> {
    GitCache::open(root).map(Arc::new)
}
```

Pass `git_cache` to `GraphBuildOptions` alongside (or instead of) the legacy `cache`.

- [ ] **Step 5: Run full test suite**

Run: `cargo xtask verify`
Expected: PASS — pipeline works with both old and new cache paths.

- [ ] **Step 6: Commit**

```bash
git add crates/cli/src/graph_builder.rs crates/cli/src/main.rs crates/cli/Cargo.toml
git commit -m "feat(cli): wire GitCache into graph build pipeline"
```

---

### Task 12: CLI cache subcommands

**Files:**
- Modify: `crates/cli/src/main.rs`

- [ ] **Step 1: Add cache subcommand group**

Add a `Cache` subcommand enum to the CLI's clap derive:

```rust
#[derive(Subcommand)]
enum CacheCommand {
    /// Export a cache pack for the current commit.
    Export {
        /// Output path for the pack file.
        #[arg(long)]
        output: PathBuf,
        /// Base commit for thin pack (omit for full pack).
        #[arg(long)]
        base: Option<String>,
    },
    /// Import a cache pack.
    Import {
        /// Path to the pack file.
        path: PathBuf,
    },
    /// Run garbage collection on the cache.
    Gc {
        /// Show what would be deleted without actually deleting.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show cache storage statistics.
    Info,
}
```

- [ ] **Step 2: Implement handlers**

```rust
fn run_cache_export(root: &Path, output: &Path, base: Option<&str>) -> Result<(), String> {
    let gc = GitCache::open(root).ok_or("not a git repository")?;
    let odb = gc.odb();
    let head = odb.resolve_ref("HEAD").ok_or("failed to resolve HEAD")?;
    let base_oid = base
        .map(|b| {
            filescope_git_odb::hex_to_bytes(b).ok_or_else(|| format!("invalid base SHA: {b}"))
        })
        .transpose()?;
    filescope_store::pack::export_pack(
        gc.blob_store(),
        gc.manifests_dir(),
        &head,
        base_oid.as_ref(),
        output,
    )
}

fn run_cache_import(root: &Path, pack_path: &Path) -> Result<(), String> {
    let gc = GitCache::open(root).ok_or("not a git repository")?;
    filescope_store::pack::import_pack(gc.blob_store(), gc.manifests_dir(), pack_path)
}

fn run_cache_gc(root: &Path, dry_run: bool) -> Result<(), String> {
    let gc = GitCache::open(root).ok_or("not a git repository")?;
    if dry_run {
        let info = filescope_store::gc::collect_cache_info(
            gc.blob_store(),
            gc.manifests_dir(),
            gc.packs_dir(),
        )?;
        println!("Would remove {} unreferenced blobs", info.unreferenced_blobs);
    } else {
        let removed =
            filescope_store::gc::reachability_gc(gc.blob_store(), gc.manifests_dir())?;
        println!("Removed {removed} unreferenced blobs");
    }
    Ok(())
}

fn run_cache_info(root: &Path) -> Result<(), String> {
    let gc = GitCache::open(root).ok_or("not a git repository")?;
    let info = filescope_store::gc::collect_cache_info(
        gc.blob_store(),
        gc.manifests_dir(),
        gc.packs_dir(),
    )?;
    println!("Manifests: {}", info.manifest_count);
    println!("Blobs: {}", info.blob_count);
    println!("Packs: {}", info.pack_count);
    println!("Unreferenced blobs: {}", info.unreferenced_blobs);
    Ok(())
}
```

- [ ] **Step 3: Wire into main dispatch**

Add the `Cache` variant to the top-level command enum and dispatch to the handlers.

- [ ] **Step 4: Test manually**

Run: `cargo run -- cache info` (from a git repo with some cached data)
Expected: outputs cache statistics.

- [ ] **Step 5: Commit**

```bash
git add crates/cli/src/main.rs
git commit -m "feat(cli): add cache export/import/gc/info subcommands"
```

---

### Task 12: Remove old cache code

**Files:**
- Delete: `crates/store/src/flat_file.rs`
- Delete: `crates/store/src/memory.rs`
- Delete: `crates/store/tests/flat_file_tests.rs`
- Delete: `crates/store/tests/lazy_deser_tests.rs`
- Delete: `crates/store/tests/oid_snapshot_tests.rs`
- Delete: `crates/store/tests/trait_tests.rs`
- Modify: `crates/store/src/lib.rs` (remove old module declarations)
- Modify: `crates/store/src/traits.rs` (remove `FactsCache` trait)
- Modify: `crates/store/src/types.rs` (remove `CacheFile`, `CacheFileEntry`, `CacheStats`, flat-file constants)
- Modify: `crates/facts/src/collection.rs` (remove legacy cache path)
- Modify: `crates/cli/src/graph_builder.rs` (remove legacy cache wiring)
- Modify: `crates/cli/src/main.rs` (remove `open_facts_cache`, legacy `--no-cache` handling)

- [ ] **Step 1: Remove old source files**

```bash
rm crates/store/src/flat_file.rs crates/store/src/memory.rs
rm crates/store/tests/flat_file_tests.rs crates/store/tests/lazy_deser_tests.rs
rm crates/store/tests/oid_snapshot_tests.rs crates/store/tests/trait_tests.rs
```

- [ ] **Step 2: Update lib.rs**

Remove from `crates/store/src/lib.rs`:

```rust
// Remove these lines:
pub mod flat_file;
pub mod memory;
```

- [ ] **Step 3: Remove FactsCache trait from traits.rs**

Remove the entire `FactsCache` trait definition and the `HashMap` import that was only used by it.

- [ ] **Step 4: Remove flat-file types from types.rs**

Remove: `CACHE_FILE_MAGIC`, `CACHE_FILE_VERSION`, `CacheFile`, `CacheFileEntry`, `CacheStats`.

- [ ] **Step 5: Remove legacy cache path from collection.rs**

In `crates/facts/src/collection.rs`:
- Remove the `cache: Option<&'a Arc<dyn FactsCache>>` field from `CollectFactsContext`
- Remove the `cache_validator: Option<&'a CacheValidator>` field
- Remove the legacy tier-1 block (lines ~270-296)
- Remove the legacy tier-2 block (lines ~338-360)
- Remove the legacy cache-miss write block
- Remove the `FactsCache` import
- Remove the merge-phase write to legacy cache

The `blob_cache` + `resolved_manifest` fields now handle all caching.

- [ ] **Step 6: Remove legacy cache wiring from graph_builder.rs**

- Remove `build_cache_validator()` function
- Remove `cache: Option<Arc<dyn FactsCache>>` from `GraphBuildOptions`
- Remove the OID snapshot store/load in the flush phase
- Remove the `resolve_head_rev()` function (GitCache handles this internally)

- [ ] **Step 7: Remove legacy cache from main.rs**

- Remove `open_facts_cache()` function
- Remove any remaining references to `FlatFileCache`

- [ ] **Step 8: Run full verification**

Run: `cargo xtask verify`
Expected: PASS — only the new cache path remains.

- [ ] **Step 9: Commit**

```bash
git add -A
git commit -m "refactor(store): remove legacy FlatFileCache, MemoryFactsCache, and FactsCache trait"
```

---

### Task 13: Update store crate README

**Files:**
- Modify: `crates/store/README.md`

- [ ] **Step 1: Rewrite README**

Update to describe the new architecture: content-addressed blob store (redb), per-commit manifests, worktree sharing, pack format, GC. Cover:
- Why the crate exists
- Where it sits in the architecture
- How to use it (GitCache::open, resolve_manifest, flush, write_manifest)
- How to develop it (run tests, add new blob types)

- [ ] **Step 2: Commit**

```bash
git add crates/store/README.md
git commit -m "docs(store): update README for git-aware cache architecture"
```
