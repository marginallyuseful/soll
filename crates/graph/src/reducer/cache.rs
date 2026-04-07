//! Type-erased, typed cache for reducers to persist data across pipeline rebuilds.
//!
//! Each reducer that needs to carry state between incremental rebuilds stores it
//! here. The cache is keyed by `TypeId`, so different reducer types get isolated
//! slots without any string-key coordination.

use std::any::{Any, TypeId};
use std::collections::HashMap;

/// Type-erased cache bucket that reducers use to persist data across rebuilds.
///
/// Values are keyed by their concrete `TypeId` — each `T: 'static` gets
/// exactly one slot. This gives each reducer type-safe, isolated storage
/// without needing string keys or manual namespacing.
///
/// # Usage
///
/// ```rust
/// use filescope_graph::reducer::cache::ReducerCache;
///
/// let mut cache = ReducerCache::new();
/// cache.insert(42u32);
/// assert_eq!(cache.get::<u32>(), Some(&42));
/// assert_eq!(cache.get::<u64>(), None);
/// ```
pub struct ReducerCache {
    entries: HashMap<TypeId, Box<dyn Any>>,
}

impl ReducerCache {
    /// Creates an empty `ReducerCache`.
    ///
    /// Call this once per pipeline instance and hand the cache to each reducer
    /// that requests state persistence. Reducers populate it on first run and
    /// read from it on subsequent incremental runs.
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// Returns a reference to the value stored for type `T`, or `None` if no
    /// value has been inserted yet.
    ///
    /// Each `T: 'static` has exactly one slot; this cannot return a stale value
    /// from a different type that happens to share a key.
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.entries
            .get(&TypeId::of::<T>())
            .and_then(|boxed| boxed.downcast_ref::<T>())
    }

    /// Inserts `value` into the cache, replacing any previously stored value
    /// for type `T`.
    ///
    /// After this call, `get::<T>()` returns `Some(&value)`. Use this during
    /// a pipeline run to update cached state so the next incremental run picks
    /// it up immediately.
    pub fn insert<T: 'static>(&mut self, value: T) {
        self.entries.insert(TypeId::of::<T>(), Box::new(value));
    }
}

impl Default for ReducerCache {
    /// Returns an empty `ReducerCache`.
    ///
    /// Delegates to [`ReducerCache::new`].
    fn default() -> Self {
        Self::new()
    }
}
