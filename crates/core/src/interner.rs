use std::path::Path;

use rustc_hash::FxHashMap;

/// Opaque handle returned by [`Interner::intern`].
///
/// Stores a `u32` index into the interner's string table. Two `InternId`s
/// are equal if and only if they refer to the same string, enabling O(1)
/// equality checks on file paths, symbol names, and module specifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct InternId(pub u32);

/// Deduplicating string table that maps strings to compact [`InternId`] handles.
///
/// Intern a string once with [`intern`](Interner::intern), then pass the
/// lightweight `InternId` everywhere. Resolve back to `&str` with
/// [`resolve`](Interner::resolve). Not thread-safe — use one per thread or
/// wrap externally.
///
/// Uses [`FxHashMap`] internally for faster hashing of short strings (file
/// paths, symbol names) compared to the default `SipHash` hasher.
#[derive(Default)]
pub struct Interner {
    map: FxHashMap<String, InternId>,
    strings: Vec<String>,
}

impl Interner {
    /// Creates an empty interner.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the [`InternId`] for `s`, inserting it if not already present.
    pub fn intern(&mut self, s: &str) -> InternId {
        if let Some(&id) = self.map.get(s) {
            return id;
        }
        debug_assert!(
            self.strings.len() < u32::MAX as usize,
            "interner capacity exceeded (2^32 strings)"
        );
        let id = InternId(self.strings.len() as u32);
        let owned = s.to_owned();
        self.map.insert(owned.clone(), id);
        self.strings.push(owned);
        id
    }

    /// Like [`intern`](Self::intern) but takes an owned [`String`], avoiding a
    /// clone when the caller already has an owned string (e.g. from
    /// deserialization or `String::from`).
    ///
    /// If the string is already interned, the passed `String` is dropped and
    /// the existing [`InternId`] is returned. Otherwise, one clone is made for
    /// the map key and the original is stored in the string table.
    pub fn intern_owned(&mut self, s: String) -> InternId {
        if let Some(&id) = self.map.get(s.as_str()) {
            return id;
        }
        debug_assert!(
            self.strings.len() < u32::MAX as usize,
            "interner capacity exceeded (2^32 strings)"
        );
        let id = InternId(self.strings.len() as u32);
        self.strings.push(s);
        self.map.insert(self.strings.last().unwrap().clone(), id);
        id
    }

    /// Resolves an [`InternId`] back to the original string slice.
    ///
    /// # Panics
    /// Panics if `id` was not produced by this interner.
    pub fn resolve(&self, id: InternId) -> &str {
        &self.strings[id.0 as usize]
    }

    /// Resolves an [`InternId`] back to the original string slice,
    /// returning `None` if the id is out of bounds.
    ///
    /// Use this instead of [`resolve`](Self::resolve) when the `InternId`
    /// may come from a different interner instance or untrusted input.
    pub fn get(&self, id: InternId) -> Option<&str> {
        self.strings.get(id.0 as usize).map(|s| s.as_str())
    }

    /// Returns the number of unique strings interned so far.
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    /// Returns `true` when no strings have been interned.
    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    /// Returns the [`InternId`] for `s` if it has already been interned,
    /// or `None` if the string is not in the table.
    pub fn lookup(&self, s: &str) -> Option<InternId> {
        self.map.get(s).copied()
    }

    /// Constructs an `Interner` from pre-built parts.
    ///
    /// Used by [`ConcurrentInterner::into_interner`](crate::ConcurrentInterner::into_interner)
    /// to hand off its internal state without re-hashing every string. The
    /// caller must ensure that `map` and `strings` are consistent: for every
    /// `(s, id)` in `map`, `strings[id.0 as usize] == s`.
    ///
    /// Also used by the cache layer to restore a persisted string table into
    /// an `Interner` before seeding a [`ConcurrentInterner`] for the parallel
    /// extraction phase.
    pub fn from_parts(map: FxHashMap<String, InternId>, strings: Vec<String>) -> Self {
        Self { map, strings }
    }

    /// Decomposes the interner into its constituent parts.
    ///
    /// Returns the forward map (string → `InternId`) and the reverse vector
    /// (`InternId` → string). This is the inverse of [`from_parts`](Self::from_parts)
    /// and enables transferring the interner's contents to a [`ConcurrentInterner`]
    /// without cloning. The caller takes ownership of both collections.
    pub fn into_parts(self) -> (FxHashMap<String, InternId>, Vec<String>) {
        (self.map, self.strings)
    }
}

/// Convenience extension for interning filesystem paths.
pub trait InternerExt {
    /// Interns the lossy UTF-8 representation of `path`.
    fn intern_path(&mut self, path: &Path) -> InternId;
}

impl InternerExt for Interner {
    fn intern_path(&mut self, path: &Path) -> InternId {
        self.intern(&path.to_string_lossy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_returns_none_for_unknown_string() {
        let interner = Interner::new();
        assert_eq!(interner.lookup("foo"), None);
    }

    #[test]
    fn lookup_returns_same_id_as_intern() {
        let mut interner = Interner::new();
        let id = interner.intern("bar");
        assert_eq!(interner.lookup("bar"), Some(id));
    }

    #[test]
    fn lookup_returns_none_after_different_string_interned() {
        let mut interner = Interner::new();
        interner.intern("baz");
        assert_eq!(interner.lookup("qux"), None);
    }

    #[test]
    fn intern_owned_returns_same_id_as_intern() {
        let mut interner = Interner::new();
        let id1 = interner.intern("hello");
        let id2 = interner.intern_owned("hello".to_owned());
        assert_eq!(id1, id2);
    }

    #[test]
    fn intern_owned_new_string() {
        let mut interner = Interner::new();
        let id = interner.intern_owned("world".to_owned());
        assert_eq!(interner.resolve(id), "world");
        assert_eq!(interner.len(), 1);
    }
}
