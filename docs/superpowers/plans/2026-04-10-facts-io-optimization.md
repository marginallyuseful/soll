# Facts I/O Optimization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reduce parallel facts collection time by ~250-300ms on 70K-file repos by eliminating stat syscalls, replacing the sequential interner merge with a concurrent interner, and improving I/O locality.

**Architecture:** Three independent changes to `collect_facts` in `crates/facts/src/collection.rs`: (A) use git index sizes to skip stat syscalls, (B) replace per-task local interners with a shared `ConcurrentInterner` backed by DashMap, (C) dispatch files in directory-sorted chunks to rayon. A new `ConcurrentInterner` type is added to `crates/core/src/concurrent_interner.rs`.

**Tech Stack:** Rust, DashMap, rayon, FxHashMap

---

## File Structure

| File | Action | Responsibility |
|------|--------|---------------|
| `crates/core/Cargo.toml` | Modify | Add `dashmap` dependency |
| `crates/core/src/concurrent_interner.rs` | Create | `ConcurrentInterner` type with `intern()`, `into_interner()` |
| `crates/core/src/lib.rs` | Modify | Re-export `ConcurrentInterner` |
| `crates/facts/src/collection.rs` | Modify | Use `ConcurrentInterner`, `index_sizes`, `par_chunks` |
| `crates/facts/src/cache_convert.rs` | Modify | Add `from_cached_concurrent()` variant |
| `crates/facts/src/extract.rs` | Modify | Accept `&ConcurrentInterner` instead of `&mut Interner` |
| `crates/cli/src/graph_builder.rs` | Modify | Build `index_sizes` map, pass to `CollectFactsContext` |
| `crates/graph/src/facts_pipeline.rs` | Modify | Thread `index_sizes` through `PipelineInput` |

---

### Task 1: Add DashMap dependency and create ConcurrentInterner

**Files:**
- Modify: `crates/core/Cargo.toml`
- Create: `crates/core/src/concurrent_interner.rs`
- Modify: `crates/core/src/lib.rs`

- [ ] **Step 1: Write failing tests for ConcurrentInterner**

Create `crates/core/src/concurrent_interner.rs` with the test module first:

```rust
//! Thread-safe string interner for parallel fact extraction.
//!
//! [`ConcurrentInterner`] provides the same deduplicating string-to-id mapping
//! as [`Interner`], but uses [`DashMap`] for lock-free concurrent access from
//! multiple rayon worker threads. After the parallel phase, call
//! [`into_interner`](ConcurrentInterner::into_interner) to produce a
//! sequential [`Interner`] for downstream single-threaded phases.

use std::sync::atomic::{AtomicU32, Ordering};

use dashmap::DashMap;

use crate::interner::{InternId, Interner};

/// Thread-safe string interner backed by [`DashMap`].
///
/// Designed for the parallel fact-extraction phase where many rayon tasks
/// intern file paths, specifiers, and symbols concurrently. Only `intern()`
/// is supported during the parallel phase; `resolve()` is available after
/// converting to a sequential [`Interner`] via [`into_interner`](Self::into_interner).
pub struct ConcurrentInterner {
    forward: DashMap<String, InternId>,
    next_id: AtomicU32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn intern_returns_same_id_for_same_string() {
        let ci = ConcurrentInterner::new();
        let id1 = ci.intern("hello");
        let id2 = ci.intern("hello");
        assert_eq!(id1, id2);
    }

    #[test]
    fn intern_returns_different_ids_for_different_strings() {
        let ci = ConcurrentInterner::new();
        let id1 = ci.intern("foo");
        let id2 = ci.intern("bar");
        assert_ne!(id1, id2);
    }

    #[test]
    fn into_interner_preserves_all_strings() {
        let ci = ConcurrentInterner::new();
        ci.intern("alpha");
        ci.intern("beta");
        ci.intern("alpha"); // duplicate
        let interner = ci.into_interner();
        assert_eq!(interner.len(), 2);
        // Both strings must be resolvable.
        let id_alpha = interner.lookup("alpha").expect("alpha missing");
        let id_beta = interner.lookup("beta").expect("beta missing");
        assert_eq!(interner.resolve(id_alpha), "alpha");
        assert_eq!(interner.resolve(id_beta), "beta");
    }

    #[test]
    fn into_interner_ids_match_concurrent_ids() {
        let ci = ConcurrentInterner::new();
        let cid_a = ci.intern("a");
        let cid_b = ci.intern("b");
        let interner = ci.into_interner();
        assert_eq!(interner.resolve(cid_a), "a");
        assert_eq!(interner.resolve(cid_b), "b");
    }

    #[test]
    fn concurrent_intern_from_multiple_threads() {
        let ci = ConcurrentInterner::new();
        let ci_ref = &ci;
        thread::scope(|s| {
            for t in 0..8 {
                s.spawn(move || {
                    for i in 0..100 {
                        // Each thread interns shared strings + unique strings.
                        ci_ref.intern("shared");
                        ci_ref.intern(&format!("t{t}_i{i}"));
                    }
                });
            }
        });
        let interner = ci.into_interner();
        // 1 shared + 8*100 unique = 801
        assert_eq!(interner.len(), 801);
        assert!(interner.lookup("shared").is_some());
    }

    #[test]
    fn len_tracks_unique_strings() {
        let ci = ConcurrentInterner::new();
        assert_eq!(ci.len(), 0);
        ci.intern("x");
        ci.intern("y");
        ci.intern("x");
        assert_eq!(ci.len(), 2);
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p filescope-core concurrent_interner`
Expected: compilation errors — `ConcurrentInterner::new`, `intern`, `into_interner`, `len` not implemented.

- [ ] **Step 3: Add dashmap dependency**

In `crates/core/Cargo.toml`, add under `[dependencies]`:

```toml
dashmap = "6"
```

- [ ] **Step 4: Implement ConcurrentInterner**

Add to `crates/core/src/concurrent_interner.rs` above the `#[cfg(test)]` module:

```rust
impl ConcurrentInterner {
    /// Creates an empty concurrent interner.
    pub fn new() -> Self {
        Self {
            forward: DashMap::new(),
            next_id: AtomicU32::new(0),
        }
    }

    /// Returns the [`InternId`] for `s`, inserting it if not already present.
    ///
    /// Thread-safe: multiple threads can call this concurrently. The DashMap
    /// entry API holds a per-shard write lock during insertion, so only one
    /// thread allocates an ID for any given string.
    pub fn intern(&self, s: &str) -> InternId {
        // Fast path: string already interned — shard read lock only.
        if let Some(entry) = self.forward.get(s) {
            return *entry.value();
        }
        // Slow path: use entry API to insert atomically.
        *self
            .forward
            .entry(s.to_owned())
            .or_insert_with(|| InternId(self.next_id.fetch_add(1, Ordering::Relaxed)))
            .value()
    }

    /// Returns the number of unique strings interned so far.
    pub fn len(&self) -> usize {
        self.forward.len()
    }

    /// Returns `true` when no strings have been interned.
    pub fn is_empty(&self) -> bool {
        self.forward.is_empty()
    }

    /// Converts this concurrent interner into a sequential [`Interner`].
    ///
    /// Drains the DashMap and builds the reverse `Vec<String>` indexed by
    /// `InternId`. The returned `Interner` supports `resolve()` and is used
    /// by downstream single-threaded phases (resolve loop, affected set).
    ///
    /// IDs produced by `intern()` during the parallel phase remain valid in
    /// the returned `Interner`.
    pub fn into_interner(self) -> Interner {
        let len = self.next_id.load(Ordering::Relaxed) as usize;
        let mut strings: Vec<String> = vec![String::new(); len];
        let mut map = rustc_hash::FxHashMap::with_capacity_and_hasher(len, Default::default());
        for (s, id) in self.forward.into_iter() {
            let idx = id.0 as usize;
            map.insert(s.clone(), id);
            strings[idx] = s;
        }
        Interner::from_parts(map, strings)
    }
}
```

- [ ] **Step 5: Add `from_parts` constructor to Interner**

In `crates/core/src/interner.rs`, add a method to `impl Interner` (after the existing `new` method):

```rust
    /// Constructs an `Interner` from pre-built parts.
    ///
    /// Used by [`ConcurrentInterner::into_interner`] to hand off its internal
    /// state without re-hashing every string. The caller must ensure that
    /// `map` and `strings` are consistent: for every `(s, id)` in `map`,
    /// `strings[id.0 as usize] == s`.
    pub(crate) fn from_parts(map: FxHashMap<String, InternId>, strings: Vec<String>) -> Self {
        Self { map, strings }
    }
```

- [ ] **Step 6: Re-export from lib.rs**

In `crates/core/src/lib.rs`, add:

```rust
pub mod concurrent_interner;
```

And add to the `pub use` block:

```rust
pub use concurrent_interner::ConcurrentInterner;
```

- [ ] **Step 7: Run tests to verify they pass**

Run: `cargo nextest run -p filescope-core concurrent_interner`
Expected: all 6 tests pass.

- [ ] **Step 8: Run full verification**

Run: `cargo xtask verify`
Expected: fmt, clippy, and all tests pass.

- [ ] **Step 9: Commit**

```bash
git add crates/core/
git commit -m "feat(core): add ConcurrentInterner backed by DashMap

Thread-safe string interner for parallel fact extraction. Uses DashMap
for concurrent intern() and converts to sequential Interner via
into_interner() for downstream phases."
```

---

### Task 2: Add `index_sizes` to CollectFactsContext and skip stat

**Files:**
- Modify: `crates/facts/src/collection.rs`
- Modify: `crates/cli/src/graph_builder.rs`
- Modify: `crates/graph/src/facts_pipeline.rs`

- [ ] **Step 1: Write failing test for index-size-based skip**

In `crates/facts/tests/collection_tests.rs`, add a test that verifies oversized files are skipped when `index_sizes` says they're over the limit. First, read the existing test patterns in the file to match them. The test should:

```rust
#[test]
fn oversized_file_skipped_via_index_sizes() {
    // Create a MemoryFs with a small file that the index claims is > 100KiB.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    fs.add_file(root.join("src/big.ts"), "export const x = 1;");

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();

    // Build index_sizes map claiming the file is 200KiB.
    let mut index_sizes = FxHashMap::default();
    index_sizes.insert("src/big.ts".to_owned(), 200 * 1024);

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &FactCollectorRegistry::new(vec![]),
        cache: None,
        cache_validator: None,
        index_sizes: Some(&index_sizes),
    };

    let (map, _profile, _timing) = collect_facts(
        &[root.join("src/big.ts")],
        &mut interner,
        &mut diagnostics,
        &ctx,
    );

    // File should be skipped — not in the facts map.
    assert!(map.is_empty(), "oversized file should be skipped");
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-facts oversized_file_skipped_via_index_sizes`
Expected: compilation error — `index_sizes` field not found on `CollectFactsContext`.

- [ ] **Step 3: Add `index_sizes` field to `CollectFactsContext`**

In `crates/facts/src/collection.rs`, add to the `CollectFactsContext` struct (after `cache_validator`):

```rust
    /// Git index file sizes for tracked files, keyed by root-relative path.
    ///
    /// When present, used to skip oversized files without a `stat` syscall.
    /// Falls back to `vfs.file_size()` for files not in this map.
    pub index_sizes: Option<&'a rustc_hash::FxHashMap<String, u32>>,
```

- [ ] **Step 4: Use `index_sizes` in the per-file extraction closure**

In the `collect_facts` function, inside the `par_iter().map(|path| { ... })` closure, replace the current size check in `extract_file_fact` with a pre-check. Add this right after the `rel_path` computation (line ~232) and before the tier-1 cache check:

```rust
            // Pre-check file size using git index data to avoid a stat syscall.
            // Falls back to the VFS stat in extract_file_fact for untracked files.
            if let (Some(ref rp), Some(sizes)) = (&rel_path, ctx.index_sizes) {
                if let Some(&size) = sizes.get(rp.as_str()) {
                    if size as usize > crate::extract::MAX_PARSE_SIZE {
                        return (
                            ExtractPayload::Empty,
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
```

Note: `MAX_PARSE_SIZE` in `extract.rs` is currently `pub(crate)` scoped — change its visibility to `pub(crate) const MAX_PARSE_SIZE` (it already is, confirm).

- [ ] **Step 5: Update all `CollectFactsContext` construction sites**

Add `index_sizes: None` to every place that creates a `CollectFactsContext`:
- `crates/graph/src/facts_pipeline.rs` — in `FactsPipelineBuilder::build` and `build_with_attribution`
- `crates/facts/tests/collection_tests.rs` — in existing test helpers
- `crates/facts/tests/collection_timing_tests.rs` — in test helpers
- `crates/facts/tests/cache_collect_tests.rs` — in test helpers

- [ ] **Step 6: Run test to verify it passes**

Run: `cargo nextest run -p filescope-facts oversized_file_skipped_via_index_sizes`
Expected: PASS.

- [ ] **Step 7: Wire `index_sizes` through from graph_builder**

In `crates/cli/src/graph_builder.rs`, after the `file_set` construction (line ~169) and before topology discovery, build the index sizes map:

```rust
    // Build index sizes from the git index for stat-free size checks.
    let index_sizes: Option<FxHashSet<String>> = snapshot.git_index.as_ref().map(|idx| {
        // Actually we need FxHashMap<String, u32>, not FxHashSet
    });
```

Corrected — in `build_graph_with_mode`, after line 170 (`let file_set: FxHashSet<String> = ...`), add:

```rust
    let index_sizes: Option<rustc_hash::FxHashMap<String, u32>> =
        snapshot.git_index.as_ref().map(|idx| {
            idx.entries()
                .iter()
                .filter_map(|e| {
                    let path = std::str::from_utf8(e.path.as_slice()).ok()?;
                    Some((path.to_owned(), e.stat.size))
                })
                .collect()
        });
```

Then pass `index_sizes.as_ref()` into `PipelineInput` (add the field there) and eventually into `CollectFactsContext`.

In `crates/graph/src/facts_pipeline.rs`, add to `PipelineInput`:

```rust
    /// Git index file sizes, keyed by root-relative path. Used to skip
    /// oversized files without stat syscalls.
    pub index_sizes: Option<&'a rustc_hash::FxHashMap<String, u32>>,
```

Thread it through `FactsPipelineBuilder::build` into the `CollectFactsContext`.

- [ ] **Step 8: Run full verification**

Run: `cargo xtask verify`
Expected: all pass.

- [ ] **Step 9: Commit**

```bash
git add crates/facts/ crates/graph/ crates/cli/
git commit -m "perf(facts): skip stat syscalls using git index file sizes

Use IndexEntry.stat.size from the parsed git index to reject oversized
files before any filesystem I/O. Falls back to vfs.file_size() for
untracked files. Eliminates ~70K stat syscalls on large repos."
```

---

### Task 3: Replace local interners with ConcurrentInterner in collect_facts

This is the largest task. It replaces the per-file local `Interner` + merge pattern with the shared `ConcurrentInterner`.

**Files:**
- Modify: `crates/facts/src/collection.rs`
- Modify: `crates/facts/src/extract.rs`
- Modify: `crates/facts/src/cache_convert.rs`
- Modify: `crates/parser/src/ts_parser.rs`
- Modify: `crates/parser/src/kotlin.rs`
- Modify: `crates/parser/src/php.rs`
- Modify: `crates/parser/src/traits.rs`

- [ ] **Step 1: Write failing test for concurrent interner in collect_facts**

In `crates/facts/tests/collection_tests.rs`, add:

```rust
#[test]
fn collect_facts_uses_shared_interner_no_merge() {
    // Verify that collect_facts produces correct facts with the concurrent
    // interner path (no local interners, no remap phase).
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    fs.add_file(
        root.join("src/a.ts"),
        "import { foo } from './b';\nexport const bar = 1;",
    );
    fs.add_file(
        root.join("src/b.ts"),
        "export function foo() {}",
    );

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &FactCollectorRegistry::new(vec![]),
        cache: None,
        cache_validator: None,
        index_sizes: None,
    };

    let (map, profile, timing) = collect_facts(
        &[root.join("src/a.ts"), root.join("src/b.ts")],
        &mut interner,
        &mut diagnostics,
        &ctx,
    );

    assert_eq!(map.len(), 2, "both files should be extracted");
    assert_eq!(profile.file_count, 2);
    // The merge phase should be 0ms since there's no remap.
    // (Can't assert exact 0 due to timing, but the code path should not remap.)

    // Verify interner has the expected strings.
    assert!(interner.lookup("src/a.ts").is_some());
    assert!(interner.lookup("src/b.ts").is_some());
}
```

- [ ] **Step 2: Run test to confirm it passes (baseline — existing code)**

Run: `cargo nextest run -p filescope-facts collect_facts_uses_shared_interner_no_merge`
Expected: PASS (this test works with the existing code too — it validates the contract that won't change).

- [ ] **Step 3: Make parser accept `&ConcurrentInterner`**

The key change: `parse_typescript` currently takes `&mut Interner`. We need it to also work with `&ConcurrentInterner`. The cleanest approach: introduce a trait `StringInterner` in `crates/core/src/interner.rs` that both types implement:

```rust
/// Trait for types that can intern strings into [`InternId`] handles.
///
/// Implemented by both [`Interner`] (single-threaded, `&mut self`) and
/// [`ConcurrentInterner`] (multi-threaded, `&self`). Callers that only need
/// `intern()` should be generic over this trait.
pub trait StringInterner {
    /// Returns the [`InternId`] for `s`, inserting it if not already present.
    fn intern(&self, s: &str) -> InternId;
}

impl StringInterner for &mut Interner {
    fn intern(&self, s: &str) -> InternId {
        // Can't call self.intern() because &mut Interner doesn't have &self method.
        // We need a different approach.
    }
}
```

Actually, the trait approach is tricky because `Interner::intern` takes `&mut self` while `ConcurrentInterner::intern` takes `&self`. A simpler approach: **make `collect_facts` create a `ConcurrentInterner`, use it in the parallel phase, then call `into_interner()` and merge the result into the caller's `&mut Interner`**.

The parser and extract functions continue to take `&mut Interner` — each rayon task creates a tiny local `Interner` that goes away. Wait, that's the current approach.

**Revised approach**: The simplest change with the most impact:

1. Create `ConcurrentInterner` before `par_iter`
2. Inside each rayon task: create a local `Interner` (keep existing code), extract the fact
3. After extraction, re-intern the local interner's strings into the `ConcurrentInterner` (not the shared `Interner`)
4. After `par_iter`, call `concurrent_interner.into_interner()` to get the shared `Interner`
5. No remap needed — during step 3, we build a local-to-concurrent ID mapping and remap in-place

Wait, this still has a remap step. The point was to eliminate it.

**Correct approach**: Change `parse_typescript` and `extract_file_fact` to accept `&ConcurrentInterner` directly. This requires changing `interner.intern()` calls from `&mut self` to `&self`. Since `ConcurrentInterner::intern` takes `&self`, this works.

Add the `StringInterner` trait but design it with `&self`:

In `crates/core/src/interner.rs`:

```rust
pub trait StringInterner: Send + Sync {
    fn intern(&self, s: &str) -> InternId;
}
```

Implement for `ConcurrentInterner` (trivially — it already has `fn intern(&self, ...)`).

For the existing single-threaded path (tests, non-parallel use), wrap `&mut Interner` in a `MutInterner` newtype or use `RefCell`. But this is getting complex.

**Simplest correct approach**: Change `extract_file_fact` to accept `&dyn StringInterner` where `StringInterner` has `fn intern(&self, s: &str) -> InternId`. Then:
- `ConcurrentInterner` implements it natively
- Add a `RefCellInterner` wrapper for tests that wraps `RefCell<Interner>`
- Or: just make `Interner::intern` take `&self` using internal mutability (`RefCell` or just `UnsafeCell` since single-threaded)

**Actually the simplest**: Use `Mutex<Interner>` as the `&dyn StringInterner` for tests. No — too much ceremony.

**Final approach — pragmatic**: Don't add a trait. Instead:
1. In `collect_facts`, create a `ConcurrentInterner`
2. In the `par_iter` closure, call `concurrent_interner.intern()` for the `file_id` (path interning) — this replaces `FileId::from_root_relative(rp, &mut local_interner)`
3. Still create a local `Interner` for the parser (it needs `&mut Interner`), but only for specifiers/symbols within that file
4. After parsing, batch-intern all local interner strings into the concurrent interner, building a remap table
5. Remap the `FileFact`'s InternIds from local space to concurrent space

This is better than the current merge because remapping happens in parallel (each thread remaps its own file's fact), rather than sequentially in the merge phase.

Let me update the plan to reflect this practical approach.

- [ ] **Step 3 (revised): Implement parallel remap in collect_facts**

In `crates/facts/src/collection.rs`, restructure the `collect_facts` function:

Before the `par_iter`:
```rust
    let concurrent = ConcurrentInterner::new();
```

Inside the `par_iter` closure, after extraction produces a `FileFact` with a `local_interner`:
```rust
            // Remap all InternIds from local interner space into the
            // concurrent interner space. This runs in parallel — each thread
            // remaps its own file's fact.
            let payload = match fact {
                Some(mut fact) => {
                    let remap = build_remap_table(&local_interner, &concurrent);
                    apply_remap(&mut fact, &remap);
                    ExtractPayload::Parsed(fact)
                }
                None => ExtractPayload::Empty,
            };
```

Where `build_remap_table` interns every string from the local interner into the concurrent interner:
```rust
fn build_remap_table(
    local: &Interner,
    concurrent: &ConcurrentInterner,
) -> Vec<InternId> {
    (0..local.len())
        .map(|i| {
            let s = local.resolve(InternId(i as u32));
            concurrent.intern(s)
        })
        .collect()
}

fn apply_remap(fact: &mut FileFact, remap: &[InternId]) {
    // Remap fact.file_id, fact.parsed.file_id, all imports, exports, etc.
    // Reuse the existing remap_* functions but with a lookup table instead
    // of re-interning.
}
```

After `par_iter`:
```rust
    // Convert concurrent interner to sequential interner for downstream.
    *interner = concurrent.into_interner();
```

The merge phase simplifies to just collecting facts and cache writes — no interning.

- [ ] **Step 4: Run tests**

Run: `cargo nextest run -p filescope-facts`
Expected: all pass.

- [ ] **Step 5: Delete dead code from merge phase**

After the parallel remap approach is working, the sequential `remap_fact` call in the merge loop is no longer needed. The merge loop simplifies:

```rust
    for (payload, local_diags, timing, needs_cache_write, t1, t2, m, read_us) in results {
        diagnostics.extend(local_diags);
        // ... accumulate stats ...
        match payload {
            ExtractPayload::Cached(ref cached) => {
                let fact = from_cached(cached, interner);
                map.insert(fact);
            }
            ExtractPayload::Parsed(fact) => {
                map.insert(fact);  // Already in concurrent interner space
            }
            ExtractPayload::Empty => {}
        }
        // Cache writes use interner (now populated from concurrent)
        if let (Some(ref fact_for_cache), Some(c)) = (&needs_cache_write, ctx.cache) {
            let write_start = Instant::now();
            c.put(fact_for_cache);
            total_write_us += write_start.elapsed().as_micros() as u64;
        }
    }
```

The `ExtractPayload::Parsed` variant no longer carries `local_interner`.

For `to_cached`: move it into the parallel phase using the local interner (before remap), which still has valid IDs. This is already the current behavior (line 327).

- [ ] **Step 6: Run full verification**

Run: `cargo xtask verify`
Expected: all pass.

- [ ] **Step 7: Commit**

```bash
git add crates/core/ crates/facts/ crates/graph/ crates/cli/
git commit -m "perf(facts): replace sequential merge with parallel remap via ConcurrentInterner

Each rayon task now remaps its own InternIds into a shared
ConcurrentInterner in parallel, instead of deferring all remapping
to a sequential merge phase. The merge loop no longer needs to
re-intern strings — it just collects pre-remapped facts.

Eliminates ~153ms sequential merge overhead on 70K-file repos."
```

---

### Task 4: Directory-sorted rayon dispatch

**Files:**
- Modify: `crates/facts/src/collection.rs`

- [ ] **Step 1: Write failing benchmark assertion**

This is a pure performance change with no behavioral difference, so we test by verifying the chunked dispatch produces the same results. Add to `crates/facts/tests/collection_tests.rs`:

```rust
#[test]
fn chunked_dispatch_produces_same_results() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    // Add files in multiple "directories"
    for dir in &["src/a", "src/b", "src/c"] {
        for i in 0..5 {
            fs.add_file(
                root.join(format!("{dir}/file{i}.ts")),
                &format!("import './file{}';\nexport const x{i} = 1;", (i + 1) % 5),
            );
        }
    }

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &FactCollectorRegistry::new(vec![]),
        cache: None,
        cache_validator: None,
        index_sizes: None,
    };

    let files: Vec<_> = ["src/a", "src/b", "src/c"]
        .iter()
        .flat_map(|dir| (0..5).map(move |i| root.join(format!("{dir}/file{i}.ts"))))
        .collect();

    let (map, profile, _) = collect_facts(&files, &mut interner, &mut diagnostics, &ctx);

    assert_eq!(map.len(), 15);
    assert_eq!(profile.file_count, 15);
}
```

- [ ] **Step 2: Run test to confirm it passes (baseline)**

Run: `cargo nextest run -p filescope-facts chunked_dispatch`
Expected: PASS.

- [ ] **Step 3: Replace `par_iter` with `par_chunks`**

In `crates/facts/src/collection.rs`, in the `collect_facts` function, change:

```rust
    let results: Vec<ExtractResult> = files
        .par_iter()
        .map(|path| {
            // ... per-file extraction ...
        })
        .collect();
```

to:

```rust
    /// Chunk size for directory-sorted rayon dispatch.
    ///
    /// Files from the git index are lexicographically sorted, so files in the
    /// same directory are adjacent. Chunking preserves this locality — each
    /// rayon task processes files from the same directory, maximizing kernel
    /// dentry cache hits and reducing path resolution overhead.
    const IO_CHUNK_SIZE: usize = 64;

    let results: Vec<ExtractResult> = files
        .par_chunks(IO_CHUNK_SIZE)
        .flat_map_iter(|chunk| chunk.iter().map(|path| {
            // ... per-file extraction (same body as before) ...
        }))
        .collect();
```

Note: `flat_map_iter` (not `flat_map`) ensures the inner iterator runs sequentially within each chunk — preserving directory locality within the chunk.

- [ ] **Step 4: Run tests**

Run: `cargo nextest run -p filescope-facts`
Expected: all pass.

- [ ] **Step 5: Run full verification**

Run: `cargo xtask verify`
Expected: all pass.

- [ ] **Step 6: Commit**

```bash
git add crates/facts/src/collection.rs
git commit -m "perf(facts): dispatch files in directory-sorted chunks to rayon

Use par_chunks(64) instead of par_iter() so each rayon task processes
files from the same directory in sequence. Since the file list from the
git index is lexicographically sorted, files in the same directory are
adjacent. This maximizes kernel dentry cache locality and reduces
path resolution overhead in open() syscalls."
```

---

### Task 5: Wire everything through integration tests and verify

**Files:**
- Modify: `crates/graph/src/facts_pipeline.rs`
- Modify: `crates/cli/src/graph_builder.rs`

- [ ] **Step 1: Verify integration tests still pass**

Run: `cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'`
Expected: PASS.

- [ ] **Step 2: Run full post-plan verification**

Run: `cargo xtask verify --post-plan`
Expected: all pass.

- [ ] **Step 3: Run performance benchmark on personio-web**

```bash
cd /Users/mario.nebl/Development/work/personio-web
for i in 1 2 3; do
  /path/to/target/release/filescope affected --changed libs/ui/src/index.ts --no-cache 2>&1 | \
    python3 -c "import sys,json; t=json.load(sys.stdin)['timing']; print(json.dumps({k:v for k,v in t.items() if not isinstance(v,dict) and not isinstance(v,list)}, indent=2))"
done
```

Expected: `factsParallelMs` ~1,500ms (down from ~1,650ms), `factsMergeMs` ~0-10ms (down from ~153ms).

- [ ] **Step 4: Commit final state if any fixups were needed**

```bash
git add -A
git commit -m "fix: post-integration fixups for facts I/O optimization"
```
