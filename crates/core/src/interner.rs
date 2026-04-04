use std::path::Path;

use rustc_hash::FxHashMap;

/// Opaque handle returned by [`Interner::intern`].
///
/// Stores a `u32` index into the interner's string table. Two `InternId`s
/// are equal if and only if they refer to the same string, enabling O(1)
/// equality checks on file paths, symbol names, and module specifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
pub struct Interner {
    map: FxHashMap<String, InternId>,
    strings: Vec<String>,
}

impl Default for Interner {
    fn default() -> Self {
        Self {
            map: FxHashMap::default(),
            strings: Vec::new(),
        }
    }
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
        let id = InternId(self.strings.len() as u32);
        self.map.insert(s.clone(), id);
        self.strings.push(s);
        id
    }

    /// Resolves an [`InternId`] back to the original string slice.
    ///
    /// # Panics
    /// Panics if `id` was not produced by this interner.
    pub fn resolve(&self, id: InternId) -> &str {
        &self.strings[id.0 as usize]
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
