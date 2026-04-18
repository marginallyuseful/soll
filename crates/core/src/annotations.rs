//! Typed key-value annotation bag with postcard-serialized values.
//!
//! [`Annotations`] provides an opaque metadata container that can be attached
//! to [`FileFact`], [`FileNode`], and [`FileEdge`] types. Collectors and
//! reducers store arbitrary typed data by serializing values with postcard
//! and keying them by string names. Consumers deserialize the values they
//! understand, ignoring keys they don't recognize.
//!
//! This design decouples producers from consumers: a barrel classifier can
//! write a `"barrel"` annotation without the core types knowing about barrel
//! semantics, and the affected-set BFS can read it without depending on the
//! classifier crate.

use serde::{de::DeserializeOwned, Deserialize, Serialize};

/// A single key-value entry in an [`Annotations`] bag.
///
/// The `key` is a human-readable string identifier (e.g. `"barrel"`,
/// `"symbols"`). The `value` is a postcard-serialized byte blob whose
/// schema is known only to the producer and consumer of that key.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Annotation {
    /// Human-readable identifier for this annotation.
    pub key: String,
    /// Postcard-serialized value bytes. Opaque to the annotations container.
    pub value: Vec<u8>,
}

/// A typed key-value bag of opaque metadata.
///
/// Used on graph nodes, edges, and file facts to carry arbitrary data from
/// collectors and reducers without hardcoding fields on the core types.
///
/// Keys are unique within a bag. Setting a key that already exists overwrites
/// the previous value. The bag preserves insertion order for keys that are
/// not overwritten.
///
/// # Serialization
///
/// Values are serialized/deserialized via postcard, a compact no-std binary
/// format. The [`set`](Annotations::set) method serializes; [`get`](Annotations::get)
/// deserializes. Type mismatches at deserialization time return `None`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Annotations {
    /// Internal storage of annotation entries.
    entries: Vec<Annotation>,
}

impl Annotations {
    /// Creates an empty annotations bag.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an annotations bag from pre-built raw entries.
    ///
    /// Used by the cache round-trip layer to reconstruct an Annotations bag
    /// from cached key-value pairs without needing to know the typed values.
    pub fn from_raw(entries: Vec<Annotation>) -> Self {
        Self { entries }
    }

    /// Serializes `value` with postcard and stores it under `key`.
    ///
    /// If `key` already exists, its value is overwritten in place.
    /// If `key` is new, it is appended to the end.
    pub fn set<T: Serialize>(&mut self, key: &str, value: &T) {
        let bytes = postcard::to_allocvec(value).expect("postcard serialization must not fail");
        if let Some(entry) = self.entries.iter_mut().find(|e| e.key == key) {
            entry.value = bytes;
        } else {
            self.entries.push(Annotation {
                key: key.to_owned(),
                value: bytes,
            });
        }
    }

    /// Serializes `value` as JSON bytes and stores it under `key`.
    ///
    /// Use this when the stored value must be readable as a
    /// [`serde_json::Value`] via [`get`](Self::get), since postcard's binary
    /// format is not compatible with `serde_json::Value`'s deserializer.
    ///
    /// If `key` already exists, its value is overwritten in place.
    /// If `key` is new, it is appended to the end.
    pub fn set_json<T: Serialize>(&mut self, key: &str, value: &T) {
        let bytes = serde_json::to_vec(value).expect("JSON serialization must not fail");
        if let Some(entry) = self.entries.iter_mut().find(|e| e.key == key) {
            entry.value = bytes;
        } else {
            self.entries.push(Annotation {
                key: key.to_owned(),
                value: bytes,
            });
        }
    }

    /// Deserializes the value stored under `key` as type `T`.
    ///
    /// Tries JSON deserialization first, then falls back to postcard. This
    /// order is critical: postcard can silently "succeed" on JSON bytes by
    /// misinterpreting the leading `"` (0x22 = 34) as a varint length prefix,
    /// producing a truncated string. JSON never accidentally succeeds on
    /// postcard bytes because raw varint prefixes are not valid JSON tokens.
    ///
    /// Returns `None` if the key is absent or if both JSON and postcard
    /// deserialization fail (e.g. the stored bytes were written with a
    /// different type).
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let entry = self.entries.iter().find(|e| e.key == key)?;
        // Try JSON first — prevents postcard from misinterpreting JSON string
        // bytes (0x22 prefix) as a varint length, which truncates the value.
        if let Ok(val) = serde_json::from_slice(&entry.value) {
            return Some(val);
        }
        // Fall back to postcard for values written via set().
        postcard::from_bytes(&entry.value).ok()
    }

    /// Returns `true` if an annotation with the given `key` exists.
    pub fn has(&self, key: &str) -> bool {
        self.entries.iter().any(|e| e.key == key)
    }

    /// Removes the annotation with the given `key`.
    ///
    /// Returns `true` if the key was present and removed, `false` otherwise.
    pub fn remove(&mut self, key: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.key != key);
        self.entries.len() < before
    }

    /// Returns an iterator over all annotation keys.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.key.as_str())
    }

    /// Returns the number of annotations in the bag.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the bag contains no annotations.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Merges all entries from `other` into `self`.
    ///
    /// For each key in `other`, if `self` already contains that key, the
    /// value is overwritten. Otherwise the entry is appended.
    pub fn merge(&mut self, other: Annotations) {
        for entry in other.entries {
            if let Some(existing) = self.entries.iter_mut().find(|e| e.key == entry.key) {
                existing.value = entry.value;
            } else {
                self.entries.push(entry);
            }
        }
    }

    /// Returns a slice of all raw annotation entries.
    ///
    /// Useful for serialization and cache round-tripping where the caller
    /// needs to iterate entries without knowing their types.
    pub fn raw_entries(&self) -> &[Annotation] {
        &self.entries
    }
}
