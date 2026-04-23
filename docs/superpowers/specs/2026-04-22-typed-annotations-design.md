# Typed annotation keys with tag-prefix serialization — design

**Date:** 2026-04-22

## Problem

The annotation system stores postcard-serialized values as opaque `Vec<u8>` blobs
keyed by string names. Since postcard is not self-describing, the JSON extraction
path (`extract_annotations` in `cli_inspect`) guesses the type by trying
deserializers in order. This is data-dependent and fragile — the same bytes can
decode as multiple unrelated types. In production, `gha.needs_graph`
(`HashMap<String, Vec<String>>`) was silently decoded as `GhaJobInfo`, producing
garbled JSON that broke CI job scheduling.

The root cause is structural: nothing ties an annotation key to the type it
carries. Producers and consumers agree on types by convention only.

## Goals

1. Make it impossible to store the wrong type under a given annotation key
   (compile-time enforcement).
2. Make it impossible to deserialize an annotation as the wrong type at JSON
   extraction time (runtime enforcement via type tag).
3. Eliminate the type-guessing code path entirely.
4. Keep the decoupled architecture: each crate defines its own annotation keys
   next to the types they own, without centralizing domain types in `soll-core`.

## Approach

Combine two mechanisms:

- **Typed keys** (`AnnotationKey<T>`) bind each annotation key to its Rust type
  at compile time. The `Annotations::set` and `get` APIs accept typed keys
  instead of string names.
- **Type-tag prefix** — a 1-byte discriminant prepended to the postcard payload
  on write. A central `TypeTag` enum in `soll-core` lists the distinct
  serialization shapes (~20 variants). The JSON extraction path reads the tag
  and dispatches to the correct deserializer — no guessing, no ordering
  sensitivity.

Cache schema bumps from v2 to v3; old caches are invalidated (no migration
code).

## Section 1 — TypeTag enum

### `crates/core/src/annotations.rs`

New enum listing every distinct serialization shape used by annotations. Each
variant maps to exactly one Rust type signature. Serialized as a raw `u8` (not
a postcard varint) so it's always a fixed 1-byte prefix.

```rust
/// Discriminant for the serialization type of an annotation value.
///
/// Prepended as a 1-byte prefix to the postcard payload in
/// [`Annotations::set`]. Consumers read the tag to dispatch to the
/// correct deserializer without guessing.
///
/// New variants must be appended at the end to preserve existing
/// discriminant values across cache schema versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TypeTag {
    Bool = 0,
    U32 = 1,
    String = 2,
    VecString = 3,
    HashMapStringString = 4,
    HashMapStringVecString = 5,
    HashMapStringVecU8 = 6,
    GhaJobInfo = 7,
    VecGhaJobInfo = 8,
    SymbolFlow = 9,
    BarrelInfo = 10,
    VecPhpDeclaration = 11,
    ExternalDependency = 12,
    GeneratedHeader = 13,
    Generated = 14,
    JestConfig = 15,
    VitestConfig = 16,
    VitestWorkspace = 17,
    VitestAliases = 18,
    BunConfig = 19,
    VecSpringRoute = 20,
}
```

Add a `from_u8(byte: u8) -> Option<TypeTag>` method for the deserialization
path.

## Section 2 — AnnotationKey\<T\>

### `crates/core/src/annotations.rs`

A zero-cost typed key binding a string name to a Rust type and its `TypeTag`.

```rust
/// A typed annotation key that binds a string name to both the Rust type
/// `T` it carries and the [`TypeTag`] used for serialization.
///
/// Defined as constants next to the types they own — each crate declares
/// its own keys without centralizing domain types in `soll-core`.
pub struct AnnotationKey<T> {
    /// The string name used as the key in the annotation bag.
    pub name: &'static str,
    /// The serialization shape discriminant.
    pub tag: TypeTag,
    _marker: PhantomData<T>,
}

impl<T> AnnotationKey<T> {
    pub const fn new(name: &'static str, tag: TypeTag) -> Self {
        Self { name, tag, _marker: PhantomData }
    }
}
```

### Key constant migration

Every existing `pub const …_KEY: &str` and bare string literal becomes an
`AnnotationKey<T>` constant. Examples:

```rust
// crates/core/src/gha.rs — replaces GHA_NEEDS_GRAPH_KEY
pub const GHA_NEEDS_GRAPH: AnnotationKey<HashMap<String, Vec<String>>> =
    AnnotationKey::new("gha.needs_graph", TypeTag::HashMapStringVecString);

// crates/graph/src/reducer/builtins/barrel_classifier.rs — replaces BARREL_KEY
pub const BARREL: AnnotationKey<BarrelInfo> =
    AnnotationKey::new("barrel", TypeTag::BarrelInfo);

// crates/facts/src/custom/jest_config.rs — currently a bare string literal
pub const JEST_CONFIG: AnnotationKey<JestConfigAnnotation> =
    AnnotationKey::new("jest_config", TypeTag::JestConfig);
```

Naming convention: drop the `_KEY` suffix (the type already communicates it's a
key).

The full list of keys to migrate (~30, many sharing the same `TypeTag`):

| Current key | Crate | Type | Tag variant |
|-------------|-------|------|-------------|
| `GHA_JOB_KEY` | core | `GhaJobInfo` | `GhaJobInfo` |
| `GHA_JOB_HASHES_KEY` | core | `HashMap<String, Vec<u8>>` | `HashMapStringVecU8` |
| `GHA_NEEDS_GRAPH_KEY` | core | `HashMap<String, Vec<String>>` | `HashMapStringVecString` |
| `GHA_JOB_USES_KEY` | core | `HashMap<String, Vec<String>>` | `HashMapStringVecString` |
| `GHA_ALL_JOBS_KEY` | core | `Vec<GhaJobInfo>` | `VecGhaJobInfo` |
| `GHA_AFFECTED_JOBS_KEY` | core | `Vec<String>` | `VecString` |
| `SYMBOL_FLOW_KEY` | core | `SymbolFlow` | `SymbolFlow` |
| `RUST_KIND_KEY` | parser | `HashMap<String, String>` | `HashMapStringString` |
| `RUST_CFG_KEY` | parser+facts | `HashMap<String, String>` | `HashMapStringString` |
| `RUST_PATH_OVERRIDE_KEY` | parser | `HashMap<String, String>` | `HashMapStringString` |
| `RUST_VISIBILITY_KEY` | parser | `HashMap<String, String>` | `HashMapStringString` |
| `"php.namespace"` | parser | `String` | `String` |
| `"kotlin.package"` | parser | `String` | `String` |
| `RUST_HAS_TEST_MODULE_KEY` | facts | `bool` | `Bool` |
| `RUST_TEST_FN_COUNT_KEY` | facts | `u32` | `U32` |
| `RUST_NESTED_VISIBILITY_KEY` | facts | `HashMap<String, String>` | `HashMapStringString` |
| `PHP_DECLARATIONS_KEY` | facts | `Vec<PhpDeclaration>` | `VecPhpDeclaration` |
| `"vitest_in_source"` | facts | `bool` | `Bool` |
| `"vitest_environment"` | facts | `String` | `String` |
| `"vitest_config"` | facts | `VitestConfig` | `VitestConfig` |
| `"vitest_workspace"` | facts | `VitestWorkspace` | `VitestWorkspace` |
| `"jest_config"` | facts | `JestConfig` | `JestConfig` |
| `"bun_config"` | facts | `BunConfig` | `BunConfig` |
| `"spring.route"` | facts | `Vec<SpringRoute>` | `VecSpringRoute` |
| `BARREL_KEY` | graph | `BarrelInfo` | `BarrelInfo` |
| `NEXTEST_FILTER_KEY` | graph | `String` | `String` |
| `MODULE_PATH_KEY` | graph | `String` | `String` |
| `"vitest_aliases"` | graph | `VitestAliases` | `VitestAliases` |
| `GENERATED_HEADER_KEY` | plugin | `GeneratedHeaderAnnotation` | `GeneratedHeader` |
| `GENERATED_KEY` | plugin | `GeneratedAnnotation` | `Generated` |
| `EXTERNAL_DEP_KEY` | resolver | `ExternalDependency` | `ExternalDependency` |

The duplicated `RUST_CFG_KEY` (defined in both parser and facts to avoid
circular deps) becomes two `AnnotationKey<HashMap<String, String>>` constants
with the same `name` and `tag` — valid because both refer to the same
serialization shape.

## Section 3 — Annotations API changes

### `crates/core/src/annotations.rs`

Replace `&str` key parameters with `&AnnotationKey<T>`:

```rust
impl Annotations {
    /// Serializes `value` with postcard, prepends the type tag, and stores
    /// it under the key's name.
    pub fn set<T: Serialize>(&mut self, key: &AnnotationKey<T>, value: &T) {
        let payload = postcard::to_allocvec(value)
            .expect("postcard serialization must not fail");
        let mut bytes = Vec::with_capacity(1 + payload.len());
        bytes.push(key.tag as u8);
        bytes.extend_from_slice(&payload);
        // upsert by key.name (same logic as today)
    }

    /// Reads the type tag, validates it matches the key, and deserializes.
    pub fn get<T: DeserializeOwned>(&self, key: &AnnotationKey<T>) -> Option<T> {
        let entry = self.entries.iter().find(|e| e.key == key.name)?;
        let (tag_byte, payload) = entry.value.split_first()?;
        if *tag_byte != key.tag as u8 {
            return None;
        }
        postcard::from_bytes(payload).ok()
    }

    pub fn has<T>(&self, key: &AnnotationKey<T>) -> bool {
        self.entries.iter().any(|e| e.key == key.name)
    }

    pub fn remove<T>(&mut self, key: &AnnotationKey<T>) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.key != key.name);
        self.entries.len() < before
    }
}
```

Methods that operate on raw entries stay unchanged: `raw_entries`, `from_raw`,
`merge`, `keys`, `len`, `is_empty`. The cache layer uses these and doesn't
interpret values.

## Section 4 — extract_annotations rewrite

### `crates/cli_inspect/src/annotate.rs`

Delete `postcard_to_json_guess` and `postcard_to_json_keyed`. Replace with
tag-based dispatch:

```rust
pub fn extract_annotations(
    annotations: &Annotations,
    filter: &DisplayFilter,
) -> HashMap<String, serde_json::Value> {
    let mut map = HashMap::new();
    for entry in annotations.raw_entries() {
        if !should_include_key(&entry.key, filter) {
            continue;
        }
        let Some((tag_byte, payload)) = entry.value.split_first() else {
            continue;
        };
        let Some(tag) = TypeTag::from_u8(*tag_byte) else {
            continue;
        };
        if let Some(val) = deserialize_by_tag(tag, payload) {
            map.insert(entry.key.clone(), val);
        }
    }
    map
}
```

`deserialize_by_tag` is an exhaustive match on `TypeTag`, calling
`try_deser::<T>` for each variant. The `HashMapStringVecU8` arm hex-encodes
the byte values (same as today).

The function must handle all `TypeTag` variants — the compiler enforces this
via the exhaustive match. Adding a new `TypeTag` variant without adding its
deserializer arm is a compile error.

## Section 5 — Cache schema bump

### `crates/store/`

Increment the schema version constant from 2 to 3. The store already handles
version mismatches by discarding the old cache and rebuilding from scratch. No
migration code needed.

## Section 6 — Testing

Three layers:

**TypeTag round-trip tests** (in `soll-core`): For each `TypeTag` variant,
serialize sample data through `Annotations::set`, read it back with `get`,
confirm the value matches. Validates the tag byte doesn't corrupt the payload.

**extract_annotations schema tests** (in `cli_inspect`): Update the existing
round-trip tests to use `AnnotationKey<T>`. Each test constructs an
`Annotations` bag, runs `extract_annotations`, and validates the JSON shape.
Catches any mismatch between producer types and consumer deserialization.

**Compile-time safety**: `AnnotationKey<T>` makes it impossible to store the
wrong type under a key — `set(&GHA_NEEDS_GRAPH, &some_job_info)` is a type
error. No test needed; the compiler is the test.

## Migration scope

All changes are mechanical and compiler-guided:

- ~30 key constants converted from `&str` to `AnnotationKey<T>` (8 bare string
  literals get a named constant first)
- All `annotations.set(KEY, &val)` call sites updated (compiler errors on type
  mismatch)
- All `annotations.get::<T>(KEY)` call sites updated (turbofish becomes
  redundant but harmless)
- `extract_annotations` rewritten, guess path deleted
- Cache schema v2 → v3
- Test call sites updated

No behavioral changes outside the annotation system. CLI JSON output is
identical — only the internal serialization format changes.
