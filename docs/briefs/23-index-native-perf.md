# 23 — Index-Native Performance Optimization

## Problem

Two operations dominate warm-cache pipeline time:

| Operation | Current cost | Target |
|---|---|---|
| **Listing** (file enumeration via gix index) | 25-40ms (93K files) | <5ms |
| **gitUnchanged** (cache invalidation via tree diff + dirty subprocess) | 400-2100ms | <10ms |

Root causes measured on personio-web (93K files, 15MB `.git/index`):

- `gix::open()` + `index_or_empty()` parse the full index into gix's rich data model (~27ms).
- `gix_diff::tree()` walks two full tree objects via the ODB (~200ms constant, regardless of how many files changed).
- `git diff --name-only HEAD` subprocess for dirty files (150-480ms, high variance).
- `git rev-parse HEAD` subprocess for HEAD resolution (~35ms).

## Approach

Replace gix-based index reading and tree-diff-based cache invalidation with:

1. A **custom minimal git index parser** that extracts only paths, OIDs, and stat fields in a single linear scan (~1.5ms for 93K entries).
2. **Index-OID diffing** against a stored snapshot to detect committed/staged changes (~3ms).
3. **Stat-based dirty detection** during the parallel `collect_facts` phase to catch unstaged modifications (~3-5ms wall-clock, parallelized).
4. **Direct `.git/HEAD` file reads** for HEAD resolution (~0.1ms).

## Design

### Component 1: `crates/git-index` — Minimal index parser

A new crate with zero heavyweight dependencies. Parses the git index v2/v3 binary format.

**Public API:**

```rust
/// A parsed git index — only the fields we need.
pub struct GitIndex {
    entries: Vec<IndexEntry>,
}

/// A single index entry.
pub struct IndexEntry {
    /// Path from the index (relative to repo root).
    pub path: BString,
    /// 20-byte SHA-1 object ID.
    pub oid: [u8; 20],
    /// Stat fields for dirty detection.
    pub stat: IndexStat,
}

/// Subset of stat fields stored in each index entry.
pub struct IndexStat {
    pub mtime_sec: u32,
    pub mtime_nsec: u32,
    pub size: u32,
}

impl GitIndex {
    /// Parse from a byte slice (mmap'd or fs::read).
    /// Supports v2 and v3. Returns None on v4 (prefix-compressed) or corruption.
    pub fn parse(data: &[u8]) -> Option<Self>;

    /// Number of entries.
    pub fn len(&self) -> usize;

    /// Iterate entries.
    pub fn entries(&self) -> &[IndexEntry];

    /// Produce (path, oid) pairs for OID snapshot storage.
    pub fn oid_pairs(&self) -> impl Iterator<Item = (&BStr, &[u8; 20])>;
}

impl IndexStat {
    /// Compare against filesystem metadata.
    /// Returns true if mtime and size match (file is clean).
    pub fn matches(&self, meta: &std::fs::Metadata) -> bool;
}
```

**Binary format (v2/v3):**

- Header: 4-byte magic `DIRC`, 4-byte version, 4-byte entry count (12 bytes).
- Per entry: 40 bytes stat fields, 20 bytes OID, 2 bytes flags (+ 2 bytes extended flags for v3 when extended bit set), NUL-terminated path, padding to 8-byte boundary.
- Extensions and footer checksum are skipped.

**v4 handling:** v4 uses prefix-compression on paths — each entry stores how many bytes to strip from the previous path, then the new suffix. No padding between entries. The parser handles this by maintaining a running path buffer and applying the strip+append for each entry. This is sequential (can't skip entries), but the parse is CPU-bound and fast — the data is already in memory. Expected ~2ms for 93K entries (same ballpark as v2/v3, slightly more CPU for the prefix decode but less I/O since v4 files are smaller).

### Component 2: Listing optimization

Replace `GitSourceDiscovery::collect_tracked_files()` for the `GitTracked` (and `Auto` on CI) code path.

**Current flow:**
1. `ensure_repo()` → `gix::open()` (~1-2ms)
2. `ensure_index()` → `repo.index_or_empty()` (~25ms)
3. Iterate entries → `Vec<PathBuf>` (~15ms)
4. `apply_filters()` — extension + exclude filtering

**New flow:**
1. `std::fs::read(".git/index")` (page-cache hit)
2. `GitIndex::parse(&bytes)` (~1.5ms)
3. Filter + collect in one pass — only allocate `PathBuf` for entries that pass extension/exclude filters

**Expected: ~2-3ms** for 93K files.

**Integration in `GitSourceDiscovery`:**

Add a `cached_raw_index: Option<(IndexFileStat, Vec<u8>, GitIndex)>` field with the same mtime+size invalidation as the existing `CachedIndex`. The raw `Vec<u8>` is kept alive so `GitIndex` entries can borrow path bytes (zero-copy where possible).

The parsed `GitIndex` is also returned to the caller (`build_graph_with_mode`) for reuse in Component 3.

**Scope:** Both `GitTracked` and `GitAll` modes use the fast index parser for tracked files.

#### Untracked file detection (`GitAll` / local dev mode)

The user's 487ms listing was measured via NAPI which uses `DiscoveryMode::Auto` → `GitAll` on local dev — so it **includes the untracked file dirwalk**.

Benchmarks on personio-web (93K files, 57K directories):

| Approach | Time |
|---|---|
| gix `dirwalk_iter()` (current) | ~1650ms |
| `ignore` crate parallel walk | ~580ms |
| `git ls-files --others` subprocess | ~2000ms |

Untracked detection is fundamentally a filesystem walk — there's no shortcut to discovering files that git doesn't know about. The `ignore` crate's parallel walker (`WalkBuilder::build_parallel`) is ~3x faster than gix dirwalk because it fans out directory reads across all cores. It already respects `.gitignore` rules natively and is already a workspace dependency (used by `crates/resolver`).

**Change:** Replace gix `dirwalk_iter()` with `ignore::WalkBuilder::build_parallel()` for untracked file collection:

```rust
fn collect_untracked_parallel(
    root: &Path,
    tracked: &HashSet<&Path>,  // from our fast index parse
) -> Vec<PathBuf> {
    let files = Mutex::new(Vec::new());
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_global(true)
        .git_ignore(true)
        .git_exclude(true)
        .threads(0)
        .build_parallel();
    walker.run(|| {
        let tracked = &tracked;
        let files = &files;
        Box::new(move |entry| {
            if let Ok(entry) = entry {
                if entry.file_type().map_or(false, |ft| ft.is_file()) {
                    let path = entry.into_path();
                    if !tracked.contains(path.as_path()) {
                        files.lock().unwrap().push(path);
                    }
                }
            }
            ignore::WalkState::Continue
        })
    });
    files.into_inner().unwrap()
}
```

This runs in parallel alongside the fast index parse (which finishes in ~2ms). The tracked-file `HashSet` is built from the already-parsed index entries (zero-copy paths). The parallel walk skips tracked files via set lookup. No gix needed.

**Expected: ~580ms** for 93K-file repos. This is the filesystem-walk floor — further optimization would require OS-level filesystem monitoring (watchman/fsmonitor), which is out of scope.

**`discover_all` new flow:**
1. Parse index via `GitIndex::parse()` (~2ms)
2. Build `HashSet` of tracked paths (~3ms)
3. Parallel `ignore` walk, filtering out tracked files (~580ms)
4. Combine tracked + untracked, apply extension/exclude filters
5. **Total: ~585ms** (down from ~1700ms with gix, and the tracked portion is ~2ms instead of ~40ms)

### Component 3: gitUnchanged optimization

Replace `compute_git_unchanged_set()` in `crates/cli/src/graph_builder.rs` with index-OID diffing and lazy stat validation.

#### 3a. OID snapshot storage

Extend the `FactsCache` trait:

```rust
pub trait FactsCache: Send + Sync {
    // ... existing methods ...

    /// Store index OID snapshot for next-run diffing.
    fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]);

    /// Load stored OID snapshot from last flush.
    fn load_oid_snapshot(&self) -> Option<HashMap<String, [u8; 20]>>;
}
```

**Storage:** Separate file alongside the facts cache (e.g., `.filescope-oids.bin`). Simple binary format: `[4 bytes: entry count LE] [per entry: 2 bytes path_len LE, path bytes, 20 bytes OID]`. No serde/postcard dependency.

Size: ~3.5 MB for 93K entries. Written atomically (write to temp + rename).

**Stored at cache flush time** alongside the existing revision. The OID snapshot and the facts cache are flushed together, so they are always consistent.

#### 3b. Upfront OID diff

After parsing the index (shared with listing), diff current OIDs against stored snapshot:

```rust
fn compute_changed_from_oid_diff(
    current_index: &GitIndex,
    stored_oids: &HashMap<String, [u8; 20]>,
) -> FxHashSet<BString> {
    let mut changed = FxHashSet::default();
    for entry in current_index.entries() {
        match stored_oids.get(entry.path.as_str()) {
            Some(old_oid) if *old_oid == entry.oid => {} // unchanged
            _ => { changed.insert(entry.path.clone()); }
        }
    }
    changed
}
```

Catches all committed + staged changes. ~3ms for 93K entries.

Deleted files (present in stored snapshot but not in current index) don't need tracking — they won't appear in the file list.

#### 3c. CacheValidator — lazy stat validation

Replaces the `FxHashSet<PathBuf>` that `collect_facts` currently receives.

```rust
/// Per-file tier-1 eligibility check: OID unchanged + stat fresh.
pub struct CacheValidator {
    /// Files whose index OID differs from stored snapshot.
    changed_oids: FxHashSet<BString>,
    /// Current index stat fields, keyed by path.
    index_stats: HashMap<BString, IndexStat>,
}

impl CacheValidator {
    pub fn new(current_index: &GitIndex, stored_oids: &HashMap<String, [u8; 20]>) -> Self;

    /// Returns true if the file is eligible for tier-1 cache lookup.
    pub fn is_unchanged(&self, abs_path: &Path, root: &Path) -> bool {
        let rel = strip_root(abs_path, root);
        if self.changed_oids.contains(rel) {
            return false;
        }
        let Some(index_stat) = self.index_stats.get(rel) else {
            return false; // untracked
        };
        match std::fs::metadata(abs_path) {
            Ok(meta) => index_stat.matches(&meta),
            Err(_) => false,
        }
    }
}
```

The `stat()` call runs inside `collect_facts`'s rayon parallel loop — one call per tier-1 candidate file, ~1us each. For 18K files across rayon threads: ~3-5ms wall-clock.

**Racy git:** If a file is modified within the same second as the last `git add`, mtime matches but content differs. `is_unchanged` returns true (false negative). The tier-1 cache hit would return stale facts. This is the same edge case git itself has. Mitigation: compare `mtime_nsec` too (available on most platforms), which reduces the window to nanosecond granularity. If paranoia is needed, a future enhancement could additionally compare the content hash on tier-1 hits — but this would defeat the purpose of tier-1. The risk is extremely low in practice.

#### 3d. HEAD resolution

Replace `resolve_head_rev_fast()` (subprocess, ~35ms) with direct file reads:

```rust
fn resolve_head_rev(root: &Path) -> Option<String> {
    let head = std::fs::read_to_string(root.join(".git/HEAD")).ok()?;
    // Detached HEAD: raw OID
    let trimmed = head.trim();
    if !trimmed.starts_with("ref: ") {
        return Some(trimmed.to_string());
    }
    // Symbolic ref: resolve through loose ref file
    let ref_path = trimmed.strip_prefix("ref: ")?;
    let loose = root.join(".git").join(ref_path);
    if let Ok(oid) = std::fs::read_to_string(&loose) {
        return Some(oid.trim().to_string());
    }
    // Packed refs fallback
    let packed = std::fs::read_to_string(root.join(".git/packed-refs")).ok()?;
    for line in packed.lines() {
        if line.starts_with('#') { continue; }
        if let Some((oid, refname)) = line.split_once(' ') {
            if refname == ref_path {
                return Some(oid.to_string());
            }
        }
    }
    None
}
```

~0.1ms (two small file reads, or three with packed-refs fallback).

### Component 4: Interface changes

#### `CacheValidator` location

`CacheValidator` lives in `crates/git-index` alongside the parser types it depends on (`IndexStat`, `BString`). `crates/facts` and `crates/cli` both depend on `crates/git-index`. The `is_unchanged` method takes generic `&Path` args — no coupling to other crates.

#### `CollectFactsContext` update

```rust
pub struct CollectFactsContext<'a> {
    // ... existing fields ...

    // Before: pub git_unchanged: Option<&'a FxHashSet<PathBuf>>,
    // After:
    pub cache_validator: Option<&'a CacheValidator>,
}
```

#### `collect_facts` tier-1 check

```rust
// Before:
if ctx.git_unchanged.is_some_and(|s| s.contains(path)) {

// After:
if ctx.cache_validator.is_some_and(|v| v.is_unchanged(path, ctx.root)) {
```

#### `PipelineInput` update

Same rename: `git_unchanged` field becomes `cache_validator: Option<&'a CacheValidator>`.

#### `build_graph_with_mode` orchestration

```rust
// Phase 1: Discover sources (now returns parsed GitIndex alongside snapshot).
let (snapshot, raw_index) = discover_sources(root, files_override, base_ref, mode)?;

// Phase 2: Topology (unchanged).

// Phase 2.5: Build CacheValidator (~4ms).
let cache_validator = opts.cache.as_ref().and_then(|cache| {
    let stored_oids = cache.load_oid_snapshot()?;
    let idx = raw_index.as_ref()?;
    Some(CacheValidator::new(idx, &stored_oids))
});
let head_rev = resolve_head_rev(root);

// Phase 3: Pipeline (passes cache_validator).
// Phase 4: Flush — store OID snapshot + head rev.
if let Some(ref c) = opts.cache {
    if let Some(ref idx) = raw_index {
        c.store_oid_snapshot(&idx.oid_pairs().collect::<Vec<_>>());
    }
    c.flush(head_rev.as_deref());
}
```

### Component 5: Remove gix entirely

With Components 1-4 replacing the hot path, the remaining gix usage is on cold paths and can be replaced with lightweight alternatives:

#### `find_git_root(dir)` → directory walk

```rust
fn find_git_root(dir: &Path) -> Option<PathBuf> {
    let mut current = std::fs::canonicalize(dir).ok()?;
    loop {
        if current.join(".git").exists() {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}
```

~0.1ms. Handles both regular repos (`.git` is a directory) and worktrees (`.git` is a file).

#### `detect_default_branch(root)` → filesystem check

```rust
fn detect_default_branch(root: &Path) -> String {
    let main_ref = root.join(".git/refs/heads/main");
    if main_ref.exists() {
        return "main".to_string();
    }
    // Check packed-refs as fallback
    if let Ok(packed) = std::fs::read_to_string(root.join(".git/packed-refs")) {
        if packed.lines().any(|l| l.ends_with(" refs/heads/main")) {
            return "main".to_string();
        }
    }
    "master".to_string()
}
```

~0.1ms (one `exists()` check, rarely needs packed-refs).

#### `compute_changed()` (tree diff for `--base`) → in-process ODB reader

A new `crates/git-odb` crate provides minimal git object reading — just enough to resolve refs to commits, read tree objects, and diff two trees by path. No subprocess, no gix.

**Public API:**

```rust
/// Minimal read-only git object database.
pub struct GitOdb {
    git_dir: PathBuf,
    // Loose objects + loaded pack index(es)
}

impl GitOdb {
    /// Open the ODB at `root/.git/objects`.
    pub fn open(root: &Path) -> Option<Self>;

    /// Read a raw git object by OID. Handles loose objects and pack files
    /// (including OFS_DELTA and REF_DELTA resolution).
    pub fn read_object(&self, oid: &[u8; 20]) -> Option<GitObject>;

    /// Resolve a ref name (e.g. "refs/heads/main") to an OID.
    /// Checks loose refs, then packed-refs.
    pub fn resolve_ref(&self, refname: &str) -> Option<[u8; 20]>;

    /// Compute changed file paths between two commits' trees.
    /// Walks both trees recursively, skipping subtrees with matching OIDs.
    /// Returns relative paths only — no content, no blobs read.
    pub fn diff_tree_paths(
        &self,
        base_oid: &[u8; 20],
        head_oid: &[u8; 20],
    ) -> Option<Vec<String>>;

    /// Find the merge-base (first common ancestor) of two commits.
    /// BFS from both commits, returns the first intersection.
    pub fn merge_base(
        &self,
        a: &[u8; 20],
        b: &[u8; 20],
    ) -> Option<[u8; 20]>;
}

/// A decompressed git object.
pub struct GitObject {
    pub kind: ObjectKind,  // Commit, Tree, Blob, Tag
    pub data: Vec<u8>,
}
```

**Implementation breakdown:**

| Component | Lines (est.) | Notes |
|---|---|---|
| Loose object reader | ~50 | zlib decompress, parse `"{type} {size}\0{data}"` |
| Pack index (`.idx` v2) lookup | ~100 | Fanout table → binary search → pack offset |
| Pack object reader (base types) | ~80 | Varint type+size, zlib decompress |
| Delta resolution (OFS_DELTA, REF_DELTA) | ~150 | Copy/insert instruction stream. The fiddly part — needs thorough testing. |
| Commit parser (extract tree OID + parents) | ~30 | Text format, parse `tree` and `parent` lines |
| Tree entry iterator | ~30 | Binary: `"{mode} {name}\0{20-byte oid}"` |
| Tree diff (recursive, path-only) | ~80 | Merge-walk sorted entries, recurse on OID mismatch, skip matching subtrees |
| Merge-base (BFS on commit DAG) | ~80 | Two-frontier BFS, first intersection = merge-base |
| **Total** | **~600** | |

The tree diff is simple — both tree entry lists are sorted by name, so it's a merge-walk:
- Same name, same OID → skip (unchanged subtree/file)
- Same name, different OID, both trees → recurse with extended path prefix
- Same name, different OID, at least one blob → record path as changed
- Name only in base → deleted (record path)
- Name only in head → added (record path)

For typical diffs (few files changed), most subtree OIDs match and the recursion short-circuits. Only a handful of tree objects are read.

**Dependencies:** Only `flate2` (already in workspace for zlib decompression). Zero git-specific dependencies.

**Testing:** Round-trip tests against the filescope repo's own pack files. Verify `diff_tree_paths` matches `git diff --name-only` output for known commit ranges. Verify `merge_base` matches `git merge-base` for known refs.

#### `compute_changed()` using ODB

```rust
fn compute_committed_changes(
    root: &Path,
    base_ref: &str,
) -> Result<Vec<PathBuf>, DiscoveryError> {
    let odb = GitOdb::open(root).ok_or(/* ... */)?;
    let base_oid = odb.resolve_ref(base_ref).ok_or(/* ... */)?;
    let head_oid = odb.resolve_ref("HEAD").ok_or(/* ... */)?;
    let changed = odb.diff_tree_paths(&base_oid, &head_oid).ok_or(/* ... */)?;
    Ok(changed.into_iter().map(|p| root.join(p)).collect())
}
```

#### `compute_merge_base()` using ODB

```rust
fn compute_merge_base(root: &Path, branch: &str) -> Result<String, DiscoveryError> {
    let odb = GitOdb::open(root).ok_or(/* ... */)?;
    let head_oid = odb.resolve_ref("HEAD").ok_or(/* ... */)?;
    let branch_oid = odb.resolve_ref(&format!("refs/heads/{branch}")).ok_or(/* ... */)?;
    let base = odb.merge_base(&head_oid, &branch_oid).ok_or(/* ... */)?;
    Ok(hex::encode(base))
}
```

#### Dependency removal

With all gix call sites replaced:
- Remove `gix`, `gix-diff`, `gix-object` from `crates/cli/Cargo.toml`
- Remove `gix` from `crates/discovery/Cargo.toml`
- Add `ignore = "0.4"` to `crates/discovery/Cargo.toml`

This removes a significant dependency subtree (~40 crates), improving compile times and reducing binary size.

## Expected performance

| Operation | Before | After |
|---|---|---|
| Listing — tracked (93K files) | 40ms (gix index) | ~2-3ms (custom parser) |
| Listing — untracked (GitAll) | ~1650ms (gix dirwalk) | ~580ms (ignore parallel) |
| gitUnchanged upfront | 400-2100ms | ~7ms |
| HEAD resolution | 35ms | ~0.1ms |
| Dirty detection | 150-480ms (subprocess) | ~3-5ms (stat, parallel) |
| **GitTracked total** | **~600-2600ms** | **~12ms** |
| **GitAll total** | **~2200-3200ms** | **~590ms** |

## Testing

### Unit tests — `crates/git-index`

- Parse valid v2 index (constructed in-memory): verify paths, OIDs, stat fields.
- Parse valid v3 index with extended flags.
- Parse valid v4 index with prefix-compressed paths: construct entries with shared prefixes, verify decoded paths match.
- Reject truncated header, bad magic, truncated entries.
- Round-trip against the filescope repo's own `.git/index`: entry count matches `git ls-files | wc -l`.
- Long paths (>0xFFF bytes): NUL-scan fallback.

### Unit tests — `CacheValidator`

- OID match + stat match → `is_unchanged` returns true.
- OID mismatch → returns false.
- OID match + stat mismatch (size or mtime) → returns false.
- File not in index (untracked) → returns false.
- File deleted from disk (stat fails) → returns false.

### Unit tests — OID snapshot storage

- Round-trip: store → load → entries match.
- Empty snapshot → loads as empty map.
- Missing file → load returns `None`.
- Corrupt/truncated file → load returns `None`.

### Unit tests — `crates/git-odb`

- **Loose object reading:** Write a known commit/tree/blob to `.git/objects/xx/...`, read it back, verify type + content.
- **Pack index lookup:** Open a real `.idx` file, look up a known OID, verify offset.
- **Pack base object reading:** Read a non-delta object from a pack file, verify content matches `git cat-file`.
- **Delta resolution (OFS_DELTA):** Read a delta object, apply delta instructions, verify result matches `git cat-file`.
- **Delta resolution (REF_DELTA):** Same for REF_DELTA variant.
- **Delta chains:** Object with 2+ levels of delta nesting resolves correctly.
- **Commit parsing:** Extract tree OID and parent OIDs from a commit object.
- **Tree entry iteration:** Parse a tree object, verify entries match `git ls-tree`.
- **Tree diff:** Compare two known commits' trees, verify changed paths match `git diff --name-only`.
- **Merge-base:** Compute merge-base for known refs, verify matches `git merge-base`.
- **Ref resolution:** Resolve loose ref, packed ref, symbolic ref (HEAD → refs/heads/main → OID).
- **Reject corrupt data:** Truncated pack, invalid magic, broken delta chain.

### Integration tests

- **Listing parity:** Compare `collect_tracked_files_fast` output against `git ls-files` (same extension filters). Must produce identical sorted file lists.
- **Cache validator parity:** Two successive `build_graph_with_mode` calls — first populates cache + OID snapshot, second uses CacheValidator. Tier-1 hit count must match or exceed the old `git_unchanged` approach.
- **Tree diff parity:** Run `GitOdb::diff_tree_paths` on filescope repo for HEAD~10..HEAD, verify output matches `git diff --name-only HEAD~10..HEAD`.
- **Merge-base parity:** Run `GitOdb::merge_base` on filescope repo, verify output matches `git merge-base`.

## Scope

**In scope:**
- New `crates/git-index` crate (v2/v3/v4 parser).
- New `crates/git-odb` crate (loose + pack object reading, delta resolution, tree diff, merge-base).
- `CacheValidator` replacing `compute_git_unchanged_set`.
- OID snapshot storage in `FactsCache` trait + `FlatFileCache` implementation.
- Direct `.git/HEAD` resolution replacing `git rev-parse` subprocess.
- Listing fast path in `GitSourceDiscovery` for both `GitTracked` and `GitAll` modes.
- Replace gix `dirwalk_iter()` with `ignore` crate parallel walk for untracked detection.
- Replace gix tree diff with in-process `GitOdb::diff_tree_paths` for `--base` flag.
- Replace `find_git_root` and `detect_default_branch` with filesystem operations.
- Remove `gix`, `gix-diff`, `gix-object` dependencies entirely.

**Not in scope:**
- Changing the facts cache file format (OID snapshot is a separate file).
- NAPI layer changes (NAPI already passes `git_unchanged: None`).

## Risks

- **Index format stability:** v2/v3 have been stable for 15+ years. v4 adds prefix-compression but the format is well-documented and straightforward to implement.
- **Delta resolution correctness:** The copy/insert instruction format in pack deltas is fiddly (bit-field encoding). This is the #1 source of bugs in from-scratch git implementations. Mitigated by extensive testing against real pack files and comparison with `git cat-file` output.
- **Racy git:** File modified in same second as last `git add` — false negative on stat check. Impact: one file gets a stale tier-1 hit. Mitigated by comparing `mtime_nsec`. Extremely rare in practice.
- **Packed refs:** HEAD resolution must handle packed refs (ref file missing, OID in `.git/packed-refs`). Handled by the fallback path.
- **Worktrees:** Git worktrees store `.git` as a file pointing to the real git dir. The index path would be different. Not in scope — filescope doesn't currently support git worktrees as analysis targets.
- **ignore crate gitignore parity:** The `ignore` crate's `.gitignore` handling is battle-tested (used by ripgrep) but may have subtle differences from git's implementation. Risk is low — any discrepancy would only affect untracked file detection, not correctness of the graph.
- **Multi-pack-index:** Repos with multiple pack files use a `.midx` file for unified lookup. Our initial implementation iterates pack files sequentially. This is correct but slower than `.midx` for repos with many packs. Can be optimized later if needed.
