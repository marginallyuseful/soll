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

use std::collections::{BTreeMap, HashMap};
use std::marker::PhantomData;

use serde::{de::DeserializeOwned, Deserialize, Serialize};

/// Discriminant byte that identifies the Rust type stored in a typed annotation.
///
/// Every typed annotation value is prefixed with a single `TypeTag` byte before
/// the postcard payload. On read-back, the tag is validated against the
/// [`AnnotationKey`]'s expected tag — a mismatch returns `None` instead of
/// attempting a wrong-type deserialization. This eliminates the class of bugs
/// where a postcard blob accidentally deserializes as the wrong type because
/// the two types happen to have compatible wire formats.
///
/// Variants are `#[repr(u8)]` so the discriminant is stable across compiler
/// versions and can be written/read as a single byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TypeTag {
    /// `bool`
    Bool = 0,
    /// `u32`
    U32 = 1,
    /// `String`
    String = 2,
    /// `Vec<String>`
    VecString = 3,
    /// `HashMap<String, String>`
    HashMapStringString = 4,
    /// `HashMap<String, Vec<String>>`
    HashMapStringVecString = 5,
    /// `HashMap<String, Vec<u8>>`
    HashMapStringVecU8 = 6,
    /// `GhaJobInfo`
    GhaJobInfo = 7,
    /// `Vec<GhaJobInfo>`
    VecGhaJobInfo = 8,
    /// `SymbolFlow`
    SymbolFlow = 9,
    /// `BarrelInfo`
    BarrelInfo = 10,
    /// `Vec<PhpDeclaration>`
    VecPhpDeclaration = 11,
    /// `ExternalDependency`
    ExternalDependency = 12,
    /// `GeneratedHeader`
    GeneratedHeader = 13,
    /// `Generated`
    Generated = 14,
    /// `JestConfig`
    JestConfig = 15,
    /// `VitestConfig`
    VitestConfig = 16,
    /// `VitestWorkspace`
    VitestWorkspace = 17,
    /// `VitestAliases`
    VitestAliases = 18,
    /// `BunConfig`
    BunConfig = 19,
    /// `Vec<SpringRoute>`
    VecSpringRoute = 20,
    /// `Vec<KotlinDeclaration>`
    VecKotlinDeclaration = 21,
    /// `[u8; 8]` — fixed-size content hash for chunk overlay nodes.
    ContentHash8 = 22,
    VecNonLiteralSpecifier = 23,
    IncompleteParse = 24,
    /// `Vec<PythonStringTarget>`
    VecPythonStringTarget = 26,
    /// `Vec<PythonPathRef>`
    VecPythonPathRef = 27,
    /// `Vec<PythonSite>`
    VecPythonSite = 28,
    /// `Vec<PythonTestLiteral>`
    VecPythonTestLiteral = 29,
    /// `Vec<PythonModuleMark>`
    VecPythonModuleMark = 30,
    /// `Vec<String>` of the directories that a Python file depends on as a whole.
    PythonDirectoryDependencies = 31,
    /// `Vec<String>` of the directories that a file reads as a whole, in any language.
    ReadInputDirectoryDependencies = 32,
}

impl TypeTag {
    /// Converts a raw byte back into a `TypeTag` variant.
    ///
    /// Returns `None` for byte values that do not correspond to any variant,
    /// making this safe to call on untrusted / cached data.
    pub fn from_u8(byte: u8) -> Option<TypeTag> {
        match byte {
            0 => Some(TypeTag::Bool),
            1 => Some(TypeTag::U32),
            2 => Some(TypeTag::String),
            3 => Some(TypeTag::VecString),
            4 => Some(TypeTag::HashMapStringString),
            5 => Some(TypeTag::HashMapStringVecString),
            6 => Some(TypeTag::HashMapStringVecU8),
            7 => Some(TypeTag::GhaJobInfo),
            8 => Some(TypeTag::VecGhaJobInfo),
            9 => Some(TypeTag::SymbolFlow),
            10 => Some(TypeTag::BarrelInfo),
            11 => Some(TypeTag::VecPhpDeclaration),
            12 => Some(TypeTag::ExternalDependency),
            13 => Some(TypeTag::GeneratedHeader),
            14 => Some(TypeTag::Generated),
            15 => Some(TypeTag::JestConfig),
            16 => Some(TypeTag::VitestConfig),
            17 => Some(TypeTag::VitestWorkspace),
            18 => Some(TypeTag::VitestAliases),
            19 => Some(TypeTag::BunConfig),
            20 => Some(TypeTag::VecSpringRoute),
            21 => Some(TypeTag::VecKotlinDeclaration),
            22 => Some(TypeTag::ContentHash8),
            23 => Some(TypeTag::VecNonLiteralSpecifier),
            24 => Some(TypeTag::IncompleteParse),
            26 => Some(TypeTag::VecPythonStringTarget),
            27 => Some(TypeTag::VecPythonPathRef),
            28 => Some(TypeTag::VecPythonSite),
            29 => Some(TypeTag::VecPythonTestLiteral),
            30 => Some(TypeTag::VecPythonModuleMark),
            31 => Some(TypeTag::PythonDirectoryDependencies),
            32 => Some(TypeTag::ReadInputDirectoryDependencies),
            _ => None,
        }
    }
}

/// Marks a payload type whose serialized bytes do not depend on hash order.
///
/// [`Annotations::set`] accepts only payloads that implement this trait.
/// `HashMap`, `HashSet`, `FxHashMap` and `FxHashSet` do not implement it, so a
/// hash collection stored with `set` fails to compile. Store a `HashMap` with
/// [`Annotations::set_map`], which writes the entries in key order.
///
/// Implement the trait for a struct or enum only when no field, at any depth,
/// is a hash collection. A downstream crate cannot implement it for a standard
/// hash collection, because the trait and the type are both foreign there:
///
/// ```compile_fail,E0117
/// use std::collections::HashMap;
/// use soll_core::annotations::OrderedPayload;
///
/// impl OrderedPayload for HashMap<String, String> {}
/// ```
pub trait OrderedPayload {}

impl OrderedPayload for bool {}
impl OrderedPayload for u8 {}
impl OrderedPayload for u32 {}
impl OrderedPayload for String {}
impl OrderedPayload for [u8; 8] {}
impl<T: OrderedPayload> OrderedPayload for Vec<T> {}
impl<K: OrderedPayload, V: OrderedPayload> OrderedPayload for std::collections::BTreeMap<K, V> {}

/// A statically-typed annotation key that pairs a string name with a [`TypeTag`].
///
/// The phantom type parameter `T` ties the key to a specific Rust type at
/// compile time, so callers cannot accidentally store a `bool` with a
/// `String`-typed key. The [`TypeTag`] is written into the value blob at
/// runtime so that readers can detect and reject type mismatches even when
/// the compile-time type is erased (e.g. after a cache round-trip).
///
/// Keys are typically declared as module-level constants:
///
/// ```ignore
/// const MY_FLAG: AnnotationKey<bool> = AnnotationKey::new("my_flag", TypeTag::Bool);
/// ```
pub struct AnnotationKey<T> {
    /// Human-readable name used as the lookup key in the [`Annotations`] bag.
    pub name: &'static str,
    /// Runtime type discriminant prepended to the serialized value bytes.
    pub tag: TypeTag,
    /// Ties this key to a specific Rust type at compile time.
    _marker: PhantomData<T>,
}

impl<T> AnnotationKey<T> {
    /// Creates a new typed annotation key.
    ///
    /// This is a `const fn` so keys can be declared as module-level constants
    /// with zero runtime cost.
    pub const fn new(name: &'static str, tag: TypeTag) -> Self {
        Self {
            name,
            tag,
            _marker: PhantomData,
        }
    }
}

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

impl Annotation {
    /// Returns `true` when the payload encodes an empty value.
    ///
    /// A typed value is one tag byte followed by the postcard payload, as
    /// [`Annotations::set`] writes it. An empty list, an empty map, an empty
    /// string, `false` and `0` encode as zero bytes only, so the check skips
    /// the tag byte and looks for any other byte. A value with no payload
    /// bytes is empty.
    pub fn is_empty(&self) -> bool {
        self.value.iter().skip(1).all(|byte| *byte == 0)
    }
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
/// format. The [`set`](Annotations::set) method serializes with a leading
/// [`TypeTag`] discriminant; [`get`](Annotations::get) validates the tag and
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

    /// Serializes `value` with postcard, prepends a 1-byte [`TypeTag`], and
    /// stores the result under `key.name`.
    ///
    /// The tag byte enables [`get`](Self::get) to reject reads with a
    /// mismatched type, eliminating accidental cross-type deserialization.
    /// If the key already exists, its value is overwritten in place.
    ///
    /// A payload with a deterministic byte form compiles:
    ///
    /// ```
    /// use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
    ///
    /// const KEY: AnnotationKey<Vec<String>> = AnnotationKey::new("k", TypeTag::VecString);
    ///
    /// let mut annotations = Annotations::new();
    /// annotations.set(&KEY, &vec!["a".to_owned()]);
    /// assert!(annotations.has(&KEY));
    /// ```
    ///
    /// A `HashMap` payload does not compile. Use [`set_map`](Self::set_map).
    ///
    /// ```compile_fail,E0277
    /// use std::collections::HashMap;
    /// use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
    ///
    /// const KEY: AnnotationKey<HashMap<String, String>> =
    ///     AnnotationKey::new("k", TypeTag::HashMapStringString);
    ///
    /// let mut annotations = Annotations::new();
    /// annotations.set(&KEY, &HashMap::new());
    /// ```
    ///
    /// An `FxHashMap` payload does not compile.
    ///
    /// ```compile_fail,E0277
    /// use rustc_hash::FxHashMap;
    /// use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
    ///
    /// const KEY: AnnotationKey<FxHashMap<String, String>> =
    ///     AnnotationKey::new("k", TypeTag::HashMapStringString);
    ///
    /// let mut annotations = Annotations::new();
    /// annotations.set(&KEY, &FxHashMap::default());
    /// ```
    ///
    /// A `HashSet` payload does not compile.
    ///
    /// ```compile_fail,E0277
    /// use std::collections::HashSet;
    /// use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
    ///
    /// const KEY: AnnotationKey<HashSet<String>> = AnnotationKey::new("k", TypeTag::VecString);
    ///
    /// let mut annotations = Annotations::new();
    /// annotations.set(&KEY, &HashSet::new());
    /// ```
    ///
    /// An `FxHashSet` payload does not compile.
    ///
    /// ```compile_fail,E0277
    /// use rustc_hash::FxHashSet;
    /// use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
    ///
    /// const KEY: AnnotationKey<FxHashSet<String>> = AnnotationKey::new("k", TypeTag::VecString);
    ///
    /// let mut annotations = Annotations::new();
    /// annotations.set(&KEY, &FxHashSet::default());
    /// ```
    ///
    /// A `Vec` that holds a `HashMap` does not compile.
    ///
    /// ```compile_fail,E0277
    /// use std::collections::HashMap;
    /// use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
    ///
    /// const KEY: AnnotationKey<Vec<HashMap<String, String>>> =
    ///     AnnotationKey::new("k", TypeTag::VecString);
    ///
    /// let mut annotations = Annotations::new();
    /// annotations.set(&KEY, &vec![HashMap::new()]);
    /// ```
    pub fn set<T: Serialize + OrderedPayload>(&mut self, key: &AnnotationKey<T>, value: &T) {
        let payload = postcard::to_allocvec(value).expect("postcard serialization must not fail");
        self.set_payload(key.name, key.tag, &payload);
    }

    /// Serializes a `HashMap` annotation with its entries in key order.
    ///
    /// The bytes are equal for equal maps and decode with [`get`](Self::get)
    /// as a `HashMap`, because postcard writes a `BTreeMap` and a `HashMap`
    /// in the same format. Use this instead of [`set`](Self::set) for map
    /// values that reach the fact cache or a cache key.
    pub fn set_map<K, V>(&mut self, key: &AnnotationKey<HashMap<K, V>>, value: &HashMap<K, V>)
    where
        K: Serialize + Ord,
        V: Serialize + OrderedPayload,
    {
        let ordered: BTreeMap<&K, &V> = value.iter().collect();
        let payload =
            postcard::to_allocvec(&ordered).expect("postcard serialization must not fail");
        self.set_payload(key.name, key.tag, &payload);
    }

    fn set_payload(&mut self, name: &'static str, tag: TypeTag, payload: &[u8]) {
        let mut bytes = Vec::with_capacity(1 + payload.len());
        bytes.push(tag as u8);
        bytes.extend_from_slice(payload);
        if let Some(entry) = self.entries.iter_mut().find(|e| e.key == name) {
            entry.value = bytes;
        } else {
            self.entries.push(Annotation {
                key: name.to_owned(),
                value: bytes,
            });
        }
    }

    /// Reads and deserializes a typed annotation stored under `key.name`.
    ///
    /// Returns `None` if the key is absent, the stored tag byte does not match
    /// `key.tag`, or postcard deserialization fails. The tag check prevents the
    /// common bug where two types with compatible postcard wire formats silently
    /// deserialize as the wrong type.
    pub fn get<T: DeserializeOwned>(&self, key: &AnnotationKey<T>) -> Option<T> {
        let entry = self.entries.iter().find(|e| e.key == key.name)?;
        let (&tag_byte, payload) = entry.value.split_first()?;
        if TypeTag::from_u8(tag_byte) != Some(key.tag) {
            return None;
        }
        postcard::from_bytes(payload).ok()
    }

    /// Reads a stored `Vec<String>` annotation as slices of the stored bytes.
    ///
    /// Returns the same strings as [`get`](Self::get) for a `Vec<String>` key,
    /// without one allocation per string. Returns `None` for an absent key, a
    /// tag mismatch or a payload that does not decode.
    pub fn get_strs(&self, key: &AnnotationKey<Vec<String>>) -> Option<Vec<&str>> {
        let entry = self.entries.iter().find(|e| e.key == key.name)?;
        let (&tag_byte, payload) = entry.value.split_first()?;
        if TypeTag::from_u8(tag_byte) != Some(key.tag) {
            return None;
        }
        postcard::from_bytes(payload).ok()
    }

    /// Returns `true` if a typed annotation with `key.name` exists.
    ///
    /// This is a key-existence check only — it does not validate the tag or
    /// attempt deserialization.
    pub fn has<T>(&self, key: &AnnotationKey<T>) -> bool {
        self.entries.iter().any(|e| e.key == key.name)
    }

    /// Removes the annotation stored under `key.name`.
    ///
    /// Returns `true` if the key was present and removed, `false` otherwise.
    pub fn remove<T>(&mut self, key: &AnnotationKey<T>) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.key != key.name);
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
