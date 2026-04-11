//! Thread-safe string interner for parallel fact extraction.
//!
//! [`ConcurrentInterner`] provides the same deduplicating string-to-id mapping
//! as [`Interner`], but uses [`DashMap`] for lock-free concurrent access from
//! multiple rayon worker threads. After the parallel phase, call
//! [`into_interner`](ConcurrentInterner::into_interner) to produce a
//! sequential [`Interner`] for downstream single-threaded phases.

use std::sync::atomic::{AtomicU32, Ordering};

use dashmap::DashMap;
use rustc_hash::FxHashMap;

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

impl Default for ConcurrentInterner {
    /// Creates an empty concurrent interner.
    ///
    /// Delegates to [`new`](Self::new).
    fn default() -> Self {
        Self::new()
    }
}

impl ConcurrentInterner {
    /// Creates an empty concurrent interner.
    pub fn new() -> Self {
        Self {
            forward: DashMap::new(),
            next_id: AtomicU32::new(0),
        }
    }

    /// Seeds a `ConcurrentInterner` from an existing sequential [`Interner`].
    ///
    /// All strings from the source interner are pre-populated in the concurrent
    /// map with their original [`InternId`] values. New strings interned after
    /// construction are assigned IDs that continue monotonically from where
    /// the source interner left off. This enables the persisted-interner
    /// optimization: load the cached string table into an [`Interner`], convert
    /// to `ConcurrentInterner` for the parallel extraction phase, and only
    /// intern genuinely new strings discovered during parsing.
    ///
    /// Takes ownership of the source interner via [`Interner::into_parts`] to
    /// avoid cloning the string data.
    pub fn from_interner(interner: Interner) -> Self {
        let (map, strings) = interner.into_parts();
        let next_id = strings.len() as u32;
        let forward = DashMap::with_capacity(strings.len());
        for (s, id) in map {
            forward.insert(s, id);
        }
        Self {
            forward,
            next_id: AtomicU32::new(next_id),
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
        let mut map = FxHashMap::with_capacity_and_hasher(len, rustc_hash::FxBuildHasher);
        for (s, id) in self.forward.into_iter() {
            let idx = id.0 as usize;
            map.insert(s.clone(), id);
            strings[idx] = s;
        }
        Interner::from_parts(map, strings)
    }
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
