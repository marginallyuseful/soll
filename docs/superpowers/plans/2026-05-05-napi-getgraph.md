# NAPI `Soll.getGraph(extras?)` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add `Soll.getGraph(extras?: string[]): FileEntry[]` to the napi binding — a single call that returns the live import graph as a per-file payload (annotations, exports, file→file edges with `rawSpecifier`/`kind`/`symbols`, and external imports).

**Architecture:** Walk the live `ImportGraph` after the build (no resolver re-runs). Decode annotations through a TypeTag-dispatched extractor relocated to a new shared crate. Surface synthetic edges with `rawSpecifier === null` as a marker. Trigger an empty `rebuild()` on warm-cache builds when `parsed_files` is empty (cheap because of the per-file blob cache).

**Tech Stack:** Rust workspace (`cargo xtask verify`), napi-rs (`#[napi(object)]` types), TypeScript ambient declarations in `crates/napi/src/index.ts`, `MemoryFs` for unit tests, postcard for annotation decoding.

**Spec:** [`docs/superpowers/specs/2026-05-05-napi-getgraph-design.md`](../specs/2026-05-05-napi-getgraph-design.md)

---

## Plan-time decisions (resolving spec's deferred questions)

Spec listed three "Open questions deferred to planning". Resolved:

1. **Warm-cache `exports`.** When `parsed_files` is empty after a graph-cache hit, trigger an empty `rebuild()` first. Matches the unmerged branch's tactic; per-file blob cache keeps it cheap.
2. **`symbols` shape.** Use a single struct with a `kind` discriminant and an optional `names` field, since `napi_derive::napi(object)` doesn't elegantly produce serde-untagged unions. The shape spec drew with `wildcard: boolean` becomes `kind: "wildcard" | "named" | "fileLevel"`. JS receives `{ kind: "named", names: ["A","B"] }`, `{ kind: "wildcard", names: null }`, etc., and `null` for "no symbol info recorded". The TypeScript declaration in `index.ts` refines to the discriminated union for ergonomics.
3. **Sort key for synthetic edges.** Sort `imports` by `(to, rawSpecifier.unwrap_or(""))`. Synthetic edges with the same `to` group together at the start of that target's bucket.

## Plan-time scope adjustment vs spec

The spec's "Option A" (move `extract_annotations` into `soll-core`) is **not feasible** — the dispatcher decodes types from `soll-graph`, `soll-facts`, `soll-jest-config`, `soll-vitest-config`, `soll-resolver`, `soll-plugin`, all of which depend on `soll-core`. Hosting the dispatcher there would create a dependency cycle.

Plan uses **the spec's Option B**: new tiny crate `soll-annotations-json` shared by `cli_inspect` and `napi`. Both gain a one-line dependency. `napi` additionally picks up `soll-jest-config` and `soll-vitest-config` transitively through it.

## Path-normalisation note

Spec mentioned `WorkspacePath::from_input`, which exists on the superseded branch but not on `feat/connect-raw-import-specifier-with-resolved-value`. Plan uses the existing `to_root_relative()` helper already in `crates/napi/src/graph_api.rs` — same job, already proven.

---

## File structure

### New crate: `crates/annotations-json/`

| File | Responsibility |
|------|---------------|
| `Cargo.toml` | Manifest. Depends on `soll-core`, `soll-facts`, `soll-graph`, `soll-jest-config`, `soll-plugin`, `soll-resolver`, `soll-vitest-config`, plus `postcard`, `serde`, `serde_json`. |
| `src/lib.rs` | Public API: `pub use decode::{decode_annotations, decode_one}`. |
| `src/decode.rs` | `decode_annotations(&Annotations) -> HashMap<String, serde_json::Value>` and the `TypeTag` dispatcher. Pure — no filtering. |
| `tests/decode_tests.rs` | Round-trip tests for several known annotation types. |
| `README.md` | One-paragraph description. |

### Modified

| File | Change |
|------|--------|
| `crates/cli_inspect/Cargo.toml` | Add `soll-annotations-json` dep. |
| `crates/cli_inspect/src/annotate.rs` | Replace inline dispatcher with delegation to `soll_annotations_json::decode_annotations`. Keep `extract_annotations` (signature unchanged) as a filter-applying wrapper. |
| `crates/napi/Cargo.toml` | Add `soll-annotations-json` dep. |
| `crates/napi/src/conversions.rs` | Add `JsFileEntry`, `JsImportEdge`, `JsExternalImport`, `JsExportRecord`, `JsSymbolFlow` types. |
| `crates/napi/src/lib.rs` | `pub mod get_graph;`. |
| `crates/napi/src/graph_api.rs` | Add `SollInner::get_graph` and `#[napi] Soll::get_graph`. |
| `crates/napi/src/index.ts` | Declare `getGraph` on `SollInstance`, plus the new `FileEntry`/`ImportEdge`/`ExternalImport`/`ExportRecord`/`SymbolFlow` types. |

### New (in existing crates)

| File | Responsibility |
|------|---------------|
| `crates/napi/src/get_graph.rs` | Pure walker: `(graph, parsed_files, interner) -> Vec<JsFileEntry>`. Builds per-file payloads, sorts, decodes annotations. |
| `crates/napi/tests/get_graph_tests.rs` | Unit tests using `SollInner` + `MemoryFs`. |

---

## Tasks

### Task 1: Bootstrap `soll-annotations-json` crate

**Files:**
- Create: `crates/annotations-json/Cargo.toml`
- Create: `crates/annotations-json/src/lib.rs`
- Create: `crates/annotations-json/src/decode.rs`
- Create: `crates/annotations-json/README.md`
- Create: `crates/annotations-json/tests/decode_tests.rs`

Workspace already uses `members = ["crates/*"]` glob — no edit needed in the root `Cargo.toml`.

- [ ] **Step 1: Create the manifest**

Write `crates/annotations-json/Cargo.toml`:

```toml
[package]
name = "soll-annotations-json"
version = "0.1.0"
edition.workspace = true
license.workspace = true

[dependencies]
soll-core = { path = "../core" }
soll-facts = { path = "../facts" }
soll-graph = { path = "../graph" }
soll-jest-config = { path = "../jest-config" }
soll-plugin = { path = "../plugin" }
soll-resolver = { path = "../resolver" }
soll-vitest-config = { path = "../vitest-config" }
postcard = "1"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

- [ ] **Step 2: Create the README**

Write `crates/annotations-json/README.md`:

```markdown
# soll-annotations-json

Decodes typed `Annotations` bags into `serde_json::Value` maps via
the `TypeTag` dispatcher. Used by `soll inspect` and the napi
`getGraph` method to expose annotations as idiomatic JSON.

The crate is pure — no filtering, no I/O. Callers add filters on top.
```

- [ ] **Step 3: Write the failing test**

Write `crates/annotations-json/tests/decode_tests.rs`:

```rust
//! Round-trip tests for `decode_annotations`. Each test attaches a typed
//! annotation and verifies the JSON shape matches the input.

use soll_annotations_json::decode_annotations;
use soll_core::annotations::Annotations;
use soll_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL};

#[test]
fn decode_barrel_info_round_trips_to_json_object() {
    let mut anns = Annotations::default();
    anns.set(&BARREL, &BarrelInfo { has_star_export: true });

    let map = decode_annotations(&anns);
    let value = map.get("barrel").expect("barrel key present");
    assert_eq!(value["hasStarExport"], serde_json::Value::Bool(true));
}

#[test]
fn decode_empty_annotations_returns_empty_map() {
    let anns = Annotations::default();
    let map = decode_annotations(&anns);
    assert!(map.is_empty());
}
```

- [ ] **Step 4: Create skeleton lib + decode module that fails the test**

Write `crates/annotations-json/src/lib.rs`:

```rust
//! Decodes typed `Annotations` bags into `serde_json::Value` maps.
//!
//! Re-exports the pure decoder; callers compose filters on top.

mod decode;

pub use decode::decode_annotations;
```

Write `crates/annotations-json/src/decode.rs`:

```rust
use std::collections::HashMap;

use soll_core::annotations::Annotations;

/// Decodes every entry in `annotations` into a JSON value, keyed by
/// annotation name.
///
/// Entries whose tag byte is unknown or whose payload fails to deserialise
/// are silently skipped — matching `soll inspect` behaviour and ensuring
/// forward compatibility when new `TypeTag` variants are added.
pub fn decode_annotations(_annotations: &Annotations) -> HashMap<String, serde_json::Value> {
    HashMap::new()
}
```

- [ ] **Step 5: Run the test and verify it fails for the right reason**

```bash
cargo test -p soll-annotations-json --test decode_tests decode_barrel_info_round_trips_to_json_object
```

Expected: FAIL with "barrel key present" panic (the stub returns an empty map).

- [ ] **Step 6: Commit the scaffold**

```bash
git add crates/annotations-json/
git commit -m "feat(annotations-json): scaffold crate with stub decoder"
```

---

### Task 2: Implement the TypeTag dispatcher

**Files:**
- Modify: `crates/annotations-json/src/decode.rs`
- Modify: `crates/annotations-json/tests/decode_tests.rs`

The reference implementation lives in `crates/cli_inspect/src/annotate.rs:67-107` (`deserialize_by_tag`). Port it without the `DisplayFilter` parameter.

- [ ] **Step 1: Extend the failing tests with two more typed annotations**

Append to `crates/annotations-json/tests/decode_tests.rs`:

```rust
use soll_core::annotations::{Annotation, TypeTag};
use soll_core::gha::GHA_AFFECTED_JOBS;

#[test]
fn decode_string_annotation_round_trips() {
    let payload = postcard::to_allocvec(&"hello".to_string())
        .expect("serialise string");
    let mut bytes = Vec::with_capacity(1 + payload.len());
    bytes.push(TypeTag::String as u8);
    bytes.extend_from_slice(&payload);
    let anns = Annotations::from_raw(vec![Annotation {
        key: "greeting".to_string(),
        value: bytes,
    }]);

    let map = decode_annotations(&anns);
    assert_eq!(map.get("greeting"), Some(&serde_json::json!("hello")));
}

#[test]
fn decode_gha_affected_jobs_round_trips() {
    let mut anns = Annotations::default();
    anns.set(
        &GHA_AFFECTED_JOBS,
        &vec!["build".to_string(), "test".to_string()],
    );

    let map = decode_annotations(&anns);
    assert_eq!(
        map.get(GHA_AFFECTED_JOBS.name),
        Some(&serde_json::json!(["build", "test"])),
    );
}

#[test]
fn decode_unknown_tag_byte_is_silently_skipped() {
    // 0xff is unused by TypeTag.
    let anns = Annotations::from_raw(vec![Annotation {
        key: "mystery".to_string(),
        value: vec![0xff, 0x00, 0x01],
    }]);

    let map = decode_annotations(&anns);
    assert!(map.is_empty(), "unknown tag must be skipped, not crash");
}
```

`Annotations::from_raw(Vec<Annotation>)` (in `crates/core/src/annotations.rs:195`) is the constructor for direct-byte injection; `Annotation { key, value }` is a public struct.

- [ ] **Step 2: Run tests and watch them fail**

```bash
cargo test -p soll-annotations-json --test decode_tests
```

Expected: 4 FAIL (stub returns empty map).

- [ ] **Step 3: Implement the dispatcher**

Replace `crates/annotations-json/src/decode.rs` body:

```rust
use std::collections::HashMap;

use soll_core::annotations::{Annotations, TypeTag};
use soll_core::{GhaJobInfo, SymbolFlow};
use soll_facts::custom::bun_config::BunTestConfig;
use soll_facts::custom::kotlin_spring_route::SpringRoute;
use soll_facts::custom::php_exports::PhpDeclaration;
use soll_graph::reducer::builtins::barrel_classifier::BarrelInfo;
use soll_jest_config::types::JestConfig;
use soll_plugin::builtins::generated::collector::GeneratedHeaderAnnotation;
use soll_plugin::builtins::generated::reducer::GeneratedAnnotation;
use soll_resolver::dependency_index::ExternalDependency;
use soll_resolver::kotlin_index::KotlinDeclaration;
use soll_vitest_config::types::{VitestConfig, VitestWorkspace};

/// Decodes every entry in `annotations` into a JSON value, keyed by
/// annotation name.
///
/// Entries whose tag byte is unknown or whose payload fails to deserialise
/// are silently skipped, ensuring forward compatibility when new
/// `TypeTag` variants are added.
pub fn decode_annotations(annotations: &Annotations) -> HashMap<String, serde_json::Value> {
    let mut map = HashMap::new();
    for entry in annotations.raw_entries() {
        let Some((&tag_byte, payload)) = entry.value.split_first() else {
            continue;
        };
        let Some(tag) = TypeTag::from_u8(tag_byte) else {
            continue;
        };
        if let Some(val) = deserialize_by_tag(tag, payload) {
            map.insert(entry.key.clone(), val);
        }
    }
    map
}

/// Deserialises a payload using the type identified by `tag`.
///
/// Adding a new `TypeTag` variant without handling it here is a compile
/// error — ensures new annotation types are never silently dropped.
fn deserialize_by_tag(tag: TypeTag, bytes: &[u8]) -> Option<serde_json::Value> {
    match tag {
        TypeTag::Bool => try_deser::<bool>(bytes),
        TypeTag::U32 => try_deser::<u32>(bytes),
        TypeTag::String => try_deser::<String>(bytes),
        TypeTag::VecString => try_deser::<Vec<String>>(bytes),
        TypeTag::HashMapStringString => try_deser::<HashMap<String, String>>(bytes),
        TypeTag::HashMapStringVecString => try_deser::<HashMap<String, Vec<String>>>(bytes),
        TypeTag::HashMapStringVecU8 => {
            let v: HashMap<String, Vec<u8>> = postcard::from_bytes(bytes).ok()?;
            let hex_map: HashMap<String, String> = v
                .into_iter()
                .map(|(k, raw)| {
                    let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
                    (k, hex)
                })
                .collect();
            serde_json::to_value(hex_map).ok()
        }
        TypeTag::GhaJobInfo => try_deser::<GhaJobInfo>(bytes),
        TypeTag::VecGhaJobInfo => try_deser::<Vec<GhaJobInfo>>(bytes),
        TypeTag::SymbolFlow => try_deser::<SymbolFlow>(bytes),
        TypeTag::BarrelInfo => try_deser::<BarrelInfo>(bytes),
        TypeTag::VecPhpDeclaration => try_deser::<Vec<PhpDeclaration>>(bytes),
        TypeTag::ExternalDependency => try_deser::<ExternalDependency>(bytes),
        TypeTag::GeneratedHeader => try_deser::<GeneratedHeaderAnnotation>(bytes),
        TypeTag::Generated => try_deser::<GeneratedAnnotation>(bytes),
        TypeTag::JestConfig => try_deser::<JestConfig>(bytes),
        TypeTag::VitestConfig => try_deser::<VitestConfig>(bytes),
        TypeTag::VitestWorkspace => try_deser::<VitestWorkspace>(bytes),
        TypeTag::VitestAliases => try_deser::<HashMap<String, String>>(bytes),
        TypeTag::BunConfig => try_deser::<BunTestConfig>(bytes),
        TypeTag::VecSpringRoute => try_deser::<Vec<SpringRoute>>(bytes),
        TypeTag::VecKotlinDeclaration => try_deser::<Vec<KotlinDeclaration>>(bytes),
        TypeTag::ContentHash8 => {
            let v: [u8; 8] = postcard::from_bytes(bytes).ok()?;
            let hex: String = v.iter().map(|b| format!("{b:02x}")).collect();
            serde_json::to_value(hex).ok()
        }
    }
}

fn try_deser<T>(bytes: &[u8]) -> Option<serde_json::Value>
where
    T: serde::de::DeserializeOwned + serde::Serialize,
{
    let v: T = postcard::from_bytes(bytes).ok()?;
    serde_json::to_value(v).ok()
}
```

- [ ] **Step 4: Run tests and verify they pass**

```bash
cargo test -p soll-annotations-json --test decode_tests
```

Expected: 4 PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/annotations-json/
git commit -m "feat(annotations-json): implement TypeTag-dispatched decoder"
```

---

### Task 3: Refactor `cli_inspect` to delegate to the new crate

**Files:**
- Modify: `crates/cli_inspect/Cargo.toml`
- Modify: `crates/cli_inspect/src/annotate.rs`

The public signature `extract_annotations(&Annotations, &DisplayFilter) -> HashMap<String, serde_json::Value>` stays unchanged. Only the internals change: decode first via the new crate, then apply the filter.

- [ ] **Step 1: Add the dependency**

In `crates/cli_inspect/Cargo.toml` `[dependencies]` section, add (alphabetically):

```toml
soll-annotations-json = { path = "../annotations-json" }
```

- [ ] **Step 2: Refactor `extract_annotations`**

Replace the body of `extract_annotations` in `crates/cli_inspect/src/annotate.rs` (lines 39-59) with a delegation that filters the decoded map. Keep `should_include_key` and the existing `#[cfg(test)] mod tests` block unchanged.

The new body:

```rust
pub fn extract_annotations(
    annotations: &Annotations,
    filter: &DisplayFilter,
) -> HashMap<String, serde_json::Value> {
    soll_annotations_json::decode_annotations(annotations)
        .into_iter()
        .filter(|(key, _)| should_include_key(key, filter))
        .collect()
}
```

Then delete `deserialize_by_tag` and `try_deser` from this file (no longer used). Remove the now-unused imports — keep only `Annotations`, `DisplayFilter`, `HashMap`, plus whatever the round-trip tests need.

- [ ] **Step 3: Run cli_inspect tests to confirm no regression**

```bash
cargo test -p soll-cli-inspect
```

Expected: all tests pass (the round-trip tests in `annotate.rs` and `tests/annotate_tests.rs` exercise the same surface and should keep working).

- [ ] **Step 4: Run a broader compile check to catch downstream consumers**

```bash
cargo check --workspace
```

Expected: success. The `soll-cli` crate calls `soll_cli_inspect::annotate::extract_annotations` at `crates/cli/src/main.rs:2274`; that path is preserved.

- [ ] **Step 5: Commit**

```bash
git add crates/cli_inspect/Cargo.toml crates/cli_inspect/src/annotate.rs
git commit -m "refactor(cli_inspect): delegate annotation decoding to soll-annotations-json"
```

---

### Task 4: Add JS-facing types in `crates/napi/src/conversions.rs`

**Files:**
- Modify: `crates/napi/Cargo.toml`
- Modify: `crates/napi/src/conversions.rs`
- Test: `crates/napi/tests/conversion_tests.rs`

- [ ] **Step 1: Add the dep**

In `crates/napi/Cargo.toml` `[dependencies]` section, add (alphabetically):

```toml
soll-annotations-json = { path = "../annotations-json" }
```

- [ ] **Step 2: Write a sanity test for the new types**

Append to `crates/napi/tests/conversion_tests.rs` (file already exists; append at end):

```rust
use soll_napi::conversions::{
    JsExportRecord, JsExternalImport, JsFileEntry, JsImportEdge, JsSymbolFlow,
};

#[test]
fn js_symbol_flow_named_constructs() {
    let f = JsSymbolFlow {
        kind: "named".to_string(),
        names: Some(vec!["A".to_string(), "B".to_string()]),
    };
    assert_eq!(f.kind, "named");
    assert_eq!(f.names.as_ref().unwrap().len(), 2);
}

#[test]
fn js_symbol_flow_wildcard_constructs() {
    let f = JsSymbolFlow {
        kind: "wildcard".to_string(),
        names: None,
    };
    assert_eq!(f.kind, "wildcard");
    assert!(f.names.is_none());
}

#[test]
fn js_file_entry_constructs_with_all_fields() {
    let entry = JsFileEntry {
        path: "src/a.ts".to_string(),
        annotations: std::collections::HashMap::new(),
        exports: vec![],
        imports: vec![JsImportEdge {
            to: "src/b.ts".to_string(),
            raw_specifier: Some("./b".to_string()),
            kind: "resolved".to_string(),
            is_type_only: false,
            symbols: None,
        }],
        external_imports: vec![JsExternalImport {
            package: "react".to_string(),
            raw_specifier: None,
        }],
    };
    assert_eq!(entry.path, "src/a.ts");
    assert_eq!(entry.imports[0].to, "src/b.ts");
    assert_eq!(entry.external_imports[0].package, "react");
}

#[test]
fn js_export_record_constructs() {
    let e = JsExportRecord {
        kind: "named".to_string(),
        names: vec!["foo".to_string()],
        source: None,
        is_type_only: false,
    };
    assert_eq!(e.kind, "named");
}
```

- [ ] **Step 3: Run the test and watch it fail (compile error)**

```bash
cargo test -p soll-napi --test conversion_tests
```

Expected: FAIL — types not declared.

- [ ] **Step 4: Add the new types**

Append to `crates/napi/src/conversions.rs` (after the existing types, before any `impl From` blocks):

```rust
/// One element of a single edge's symbol-flow info.
///
/// Cross-FFI shape: a single struct with a string discriminant and an
/// optional names list. JS consumers refine via the TypeScript declaration
/// in `index.ts` to the discriminated union
/// `{ kind: "wildcard" } | { kind: "named"; names: string[] }
///   | { kind: "fileLevel" }`.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsSymbolFlow {
    /// `"wildcard"`, `"named"`, or `"fileLevel"`.
    pub kind: String,
    /// Present only when `kind == "named"`. `None` for `"wildcard"` and
    /// `"fileLevel"`.
    pub names: Option<Vec<String>>,
}

/// A single export declaration on a file entry.
///
/// Mirrors the fields on the parser's `ExportRecord`. `source` is the raw
/// re-export specifier (e.g. `"./bar"`) for re-export kinds; `None` for
/// local exports.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsExportRecord {
    /// `"named"`, `"default"`, `"reExportNamed"`, `"reExportWildcard"`,
    /// or `"reExportNamespace"`.
    pub kind: String,
    /// Exported binding names visible to importers. Empty for wildcard
    /// re-exports.
    pub names: Vec<String>,
    /// Source specifier for re-exports; `None` for local exports.
    pub source: Option<String>,
    /// Whether this is `export type { … }`.
    pub is_type_only: bool,
}

/// A single outgoing file→file edge.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsImportEdge {
    /// Root-relative path of the imported file.
    pub to: String,
    /// Raw import specifier as written in source. `None` for synthetic
    /// edges (added by reducers, not present in source).
    pub raw_specifier: Option<String>,
    /// `"resolved"`, `"unresolved"`, `"typeOnly"`, `"dynamic"`, or
    /// `"sideEffect"`.
    pub kind: String,
    /// Mirrors `FileEdge.is_type_only`. Note that `kind == "typeOnly"`
    /// implies this is `true`.
    pub is_type_only: bool,
    /// Symbol-level info. `None` when the edge has no symbol-flow record.
    pub symbols: Option<JsSymbolFlow>,
}

/// A single outgoing file→external-package edge.
///
/// `raw_specifier` is always `None` in v1 — the external-imported-by index
/// does not currently carry per-edge specifiers. Reserved for a follow-up.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsExternalImport {
    /// Package name (e.g. `"react"`, `"@trpc/server"`).
    pub package: String,
    /// Always `None` in v1.
    pub raw_specifier: Option<String>,
}

/// One per-file payload in the result of `Soll::get_graph`.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsFileEntry {
    /// Root-relative path of the file (e.g. `"src/utils.ts"`).
    pub path: String,
    /// Decoded annotations keyed by name. Values are JSON; the schema
    /// varies per key. Unknown / undecodable annotations are dropped.
    pub annotations: std::collections::HashMap<String, serde_json::Value>,
    /// Exports declared by the file.
    pub exports: Vec<JsExportRecord>,
    /// Outgoing file→file edges, sorted by `(to, raw_specifier)`.
    pub imports: Vec<JsImportEdge>,
    /// Outgoing file→external-package edges, sorted by
    /// `(package, raw_specifier)`.
    pub external_imports: Vec<JsExternalImport>,
}
```

- [ ] **Step 5: Run the test and verify it passes**

```bash
cargo test -p soll-napi --test conversion_tests
```

Expected: all PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/napi/Cargo.toml crates/napi/src/conversions.rs crates/napi/tests/conversion_tests.rs
git commit -m "feat(napi): add JsFileEntry / JsImportEdge / JsExternalImport / JsExportRecord / JsSymbolFlow types"
```

---

### Task 5: Implement `SollInner::get_graph` — empty graph

**Files:**
- Create: `crates/napi/src/get_graph.rs`
- Modify: `crates/napi/src/lib.rs`
- Modify: `crates/napi/src/graph_api.rs`
- Test: `crates/napi/tests/get_graph_tests.rs`

- [ ] **Step 1: Write the failing test**

Create `crates/napi/tests/get_graph_tests.rs`:

```rust
//! Tests for `SollInner::get_graph`. Use `MemoryFs` so the napi runtime
//! is not required.

use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

fn build(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, fs);
    inner
}

#[test]
fn get_graph_empty_workspace_returns_empty_vec() {
    let fs = MemoryFs::new();
    let mut inner = build(&fs, "project", &[]);

    let entries = inner.get_graph(None, &fs);
    assert!(entries.is_empty(), "expected empty result, got {entries:?}");
}
```

- [ ] **Step 2: Watch it fail (compile error)**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: FAIL — `get_graph` not declared.

- [ ] **Step 3: Create the walker module skeleton**

Write `crates/napi/src/get_graph.rs`:

```rust
//! Walker that converts the live `ImportGraph` into a sorted vector of
//! per-file `JsFileEntry` payloads for the `getGraph` napi method.
//!
//! Pure — given the build result, the walker is a serialisation pass.

use crate::conversions::JsFileEntry;
use soll_graph::facts_pipeline::GraphBuildResult;

/// Builds the per-file payloads from a finished `GraphBuildResult`.
///
/// Sorted ascending by file path. Includes every node in the graph.
pub fn build_entries(_result: &GraphBuildResult) -> Vec<JsFileEntry> {
    Vec::new()
}
```

- [ ] **Step 4: Wire the module**

In `crates/napi/src/lib.rs`, append:

```rust
pub mod get_graph;
```

- [ ] **Step 5: Add `SollInner::get_graph`**

In `crates/napi/src/graph_api.rs`, append a method to the `impl SollInner` block (find the `}` that closes `impl SollInner`, insert before it):

```rust
    /// Returns the full import graph as a sorted vector of per-file payloads.
    ///
    /// `extras` is an optional list of file paths (absolute or root-relative)
    /// to force-include. Each is checked on disk:
    /// - missing files are silently dropped;
    /// - files already in the graph are no-ops;
    /// - new files trigger an internal rebuild that mutates the live graph.
    ///
    /// Per-entry payloads carry decoded annotations, exports, file→file edges
    /// (with `rawSpecifier`, `kind`, `isTypeOnly`, `symbols`), and
    /// file→external-package edges. See `crate::get_graph` for the walker.
    pub fn get_graph(
        &mut self,
        _extras: Option<Vec<String>>,
        _vfs: &dyn Vfs,
    ) -> Vec<crate::conversions::JsFileEntry> {
        crate::get_graph::build_entries(&self.result)
    }
```

- [ ] **Step 6: Run the test and verify it passes**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: PASS (empty in, empty out).

- [ ] **Step 7: Commit**

```bash
git add crates/napi/src/get_graph.rs crates/napi/src/lib.rs crates/napi/src/graph_api.rs crates/napi/tests/get_graph_tests.rs
git commit -m "feat(napi): scaffold SollInner::get_graph with empty-graph case"
```

---

### Task 6: Walk file→file edges (kinds, rawSpecifier, isTypeOnly)

**Files:**
- Modify: `crates/napi/src/get_graph.rs`
- Modify: `crates/napi/tests/get_graph_tests.rs`

- [ ] **Step 1: Write failing tests covering all five edge kinds**

Append to `crates/napi/tests/get_graph_tests.rs`:

```rust
fn entry<'a>(entries: &'a [soll_napi::conversions::JsFileEntry], path: &str)
    -> &'a soll_napi::conversions::JsFileEntry
{
    entries
        .iter()
        .find(|e| e.path == path)
        .unwrap_or_else(|| panic!("no entry for {path}, got {:?}",
            entries.iter().map(|e| &e.path).collect::<Vec<_>>()))
}

#[test]
fn get_graph_resolved_file_to_file_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.ts", "export const x = 1;");
    fs.add_file("project/app.ts", "import { x } from './utils';");
    let mut inner = build(
        &fs, "project",
        &["project/app.ts", "project/utils.ts"],
    );

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    assert_eq!(app.imports.len(), 1, "{:?}", app.imports);
    let edge = &app.imports[0];
    assert_eq!(edge.to, "utils.ts");
    assert_eq!(edge.kind, "resolved");
    assert_eq!(edge.raw_specifier.as_deref(), Some("./utils"));
    assert!(!edge.is_type_only);
}

#[test]
fn get_graph_unresolved_edge_preserves_raw_specifier() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/broken.ts", "import { x } from './missing';");
    let mut inner = build(&fs, "project", &["project/broken.ts"]);

    let entries = inner.get_graph(None, &fs);
    let broken = entry(&entries, "broken.ts");
    let unresolved = broken
        .imports
        .iter()
        .find(|e| e.kind == "unresolved")
        .unwrap_or_else(|| panic!("no unresolved edge in {:?}", broken.imports));
    assert_eq!(unresolved.raw_specifier.as_deref(), Some("./missing"));
}

#[test]
fn get_graph_type_only_import_kind_and_flag() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/types.ts", "export type T = string;");
    fs.add_file("project/app.ts", "import type { T } from './types';");
    let mut inner = build(
        &fs, "project",
        &["project/app.ts", "project/types.ts"],
    );

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "types.ts").unwrap();
    assert_eq!(edge.kind, "typeOnly");
    assert!(edge.is_type_only);
}

#[test]
fn get_graph_dynamic_import_kind() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lazy.ts", "export const x = 1;");
    fs.add_file(
        "project/app.ts",
        "const m = await import('./lazy'); console.log(m);",
    );
    let mut inner = build(
        &fs, "project",
        &["project/app.ts", "project/lazy.ts"],
    );

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "lazy.ts").unwrap();
    assert_eq!(edge.kind, "dynamic");
}

#[test]
fn get_graph_side_effect_import_kind() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/polyfill.ts", "globalThis.foo = 1;");
    fs.add_file("project/app.ts", "import './polyfill';");
    let mut inner = build(
        &fs, "project",
        &["project/app.ts", "project/polyfill.ts"],
    );

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "polyfill.ts").unwrap();
    assert_eq!(edge.kind, "sideEffect");
}
```

- [ ] **Step 2: Watch them fail**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: 5 new FAIL — entries are still empty.

- [ ] **Step 3: Implement the file→file walker**

Replace `crates/napi/src/get_graph.rs`:

```rust
//! Walker that converts the live `ImportGraph` into a sorted vector of
//! per-file `JsFileEntry` payloads for the `getGraph` napi method.
//!
//! Pure — given the build result, the walker is a serialisation pass.

use std::collections::HashMap;

use soll_graph::facts_pipeline::GraphBuildResult;
use soll_graph::types::{EdgeKind, FileEdge, FileNode};

use crate::conversions::{JsExportRecord, JsExternalImport, JsFileEntry, JsImportEdge, JsSymbolFlow};

/// Builds the per-file payloads from a finished `GraphBuildResult`.
///
/// Sorted ascending by file path. Includes every node in the graph.
pub fn build_entries(result: &GraphBuildResult) -> Vec<JsFileEntry> {
    let interner = &result.interner;
    let graph = &result.graph;

    let mut entries: Vec<JsFileEntry> = graph
        .nodes()
        .map(|node| build_one(node, graph, interner))
        .collect();

    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

fn build_one(
    node: &FileNode,
    graph: &soll_graph::types::ImportGraph,
    interner: &soll_core::interner::Interner,
) -> JsFileEntry {
    let mut imports: Vec<JsImportEdge> = graph
        .imports(node.file_id)
        .map(|edge| edge_to_js(edge, graph, interner))
        .collect();

    imports.sort_by(|a, b| {
        a.to.cmp(&b.to).then_with(|| {
            a.raw_specifier
                .as_deref()
                .unwrap_or("")
                .cmp(b.raw_specifier.as_deref().unwrap_or(""))
        })
    });

    JsFileEntry {
        path: node.path.as_str().to_owned(),
        annotations: HashMap::new(),       // wired in Task 10
        exports: Vec::<JsExportRecord>::new(), // wired in Task 9
        imports,
        external_imports: Vec::<JsExternalImport>::new(), // wired in Task 8
    }
}

fn edge_to_js(
    edge: &FileEdge,
    graph: &soll_graph::types::ImportGraph,
    interner: &soll_core::interner::Interner,
) -> JsImportEdge {
    let to = graph
        .node(edge.to)
        .map(|n| n.path.as_str().to_owned())
        .unwrap_or_default();

    let raw_specifier = edge
        .raw_specifier
        .as_ref()
        .map(|spec| interner.resolve(spec.0).to_owned());

    JsImportEdge {
        to,
        raw_specifier,
        kind: edge_kind_str(edge.kind).to_owned(),
        is_type_only: edge.is_type_only,
        symbols: None,                     // wired in Task 7
    }
}

fn edge_kind_str(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Resolved => "resolved",
        EdgeKind::Unresolved => "unresolved",
        EdgeKind::TypeOnly => "typeOnly",
        EdgeKind::Dynamic => "dynamic",
        EdgeKind::SideEffect => "sideEffect",
    }
}
```

Verified APIs on this branch: `GraphBuildResult.interner: Interner`, `Interner::resolve(InternId) -> &str` (`crates/core/src/interner.rs:75`), `ModuleSpecifier(pub InternId)` tuple newtype (`crates/core/src/ids.rs:22`) — `spec.0` extracts the inner id.

- [ ] **Step 4: Run tests and watch them pass**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: all PASS, including the empty-graph test from Task 5.

- [ ] **Step 5: Commit**

```bash
git add crates/napi/src/get_graph.rs crates/napi/tests/get_graph_tests.rs
git commit -m "feat(napi): walk file→file edges with kind, rawSpecifier, isTypeOnly"
```

---

### Task 7: Map `symbol_flow` to `JsSymbolFlow`

**Files:**
- Modify: `crates/napi/src/get_graph.rs`
- Modify: `crates/napi/tests/get_graph_tests.rs`

- [ ] **Step 1: Write failing tests for the three symbol-flow shapes**

Append to `crates/napi/tests/get_graph_tests.rs`:

```rust
#[test]
fn get_graph_symbol_flow_named() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lib.ts", "export const a = 1; export const b = 2;");
    fs.add_file("project/app.ts", "import { a, b } from './lib';");
    let mut inner = build(&fs, "project", &["project/app.ts", "project/lib.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "lib.ts").unwrap();
    let sym = edge.symbols.as_ref().expect("expected symbol flow");
    assert_eq!(sym.kind, "named");
    let names = sym.names.as_ref().expect("named must carry names");
    assert!(names.iter().any(|n| n == "a"));
    assert!(names.iter().any(|n| n == "b"));
}

#[test]
fn get_graph_symbol_flow_wildcard_namespace_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lib.ts", "export const a = 1;");
    fs.add_file("project/app.ts", "import * as ns from './lib';");
    let mut inner = build(&fs, "project", &["project/app.ts", "project/lib.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "lib.ts").unwrap();
    let sym = edge.symbols.as_ref().expect("expected symbol flow");
    assert_eq!(sym.kind, "wildcard");
    assert!(sym.names.is_none(), "wildcard carries no names");
}

#[test]
fn get_graph_symbol_flow_file_level_for_side_effect() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/polyfill.ts", "globalThis.foo = 1;");
    fs.add_file("project/app.ts", "import './polyfill';");
    let mut inner = build(&fs, "project", &["project/app.ts", "project/polyfill.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "polyfill.ts").unwrap();
    // Side-effect imports either carry SymbolFlow::file_level() or have
    // symbol_flow == None; both render as either kind == "fileLevel" or
    // symbols == None on the JS side.
    match edge.symbols.as_ref() {
        None => { /* acceptable */ }
        Some(s) => assert_eq!(s.kind, "fileLevel"),
    }
}
```

- [ ] **Step 2: Watch them fail**

```bash
cargo test -p soll-napi --test get_graph_tests get_graph_symbol_flow
```

Expected: FAIL — `symbols` is always `None` from Task 6.

- [ ] **Step 3: Implement the mapping**

In `crates/napi/src/get_graph.rs`, replace the `symbols: None,` line in `edge_to_js` with `symbols: edge.symbol_flow.as_ref().map(symbol_flow_to_js),` and add the helper function plus the `SymbolFlow` import:

```rust
use soll_core::SymbolFlow;
```

```rust
fn symbol_flow_to_js(
    flow: &SymbolFlow,
    interner: &soll_core::interner::Interner,
) -> JsSymbolFlow {
    if flow.is_wildcard {
        JsSymbolFlow {
            kind: "wildcard".to_string(),
            names: None,
        }
    } else if flow.names.is_empty() {
        JsSymbolFlow {
            kind: "fileLevel".to_string(),
            names: None,
        }
    } else {
        let names = flow
            .names
            .iter()
            .map(|sid| interner.resolve(sid.0).to_owned())
            .collect();
        JsSymbolFlow {
            kind: "named".to_string(),
            names: Some(names),
        }
    }
}
```

`SymbolId(pub InternId)` is a tuple newtype (`crates/core/src/ids.rs:15`); `sid.0` extracts the `InternId`, then `interner.resolve(...)` returns `&str`.

Update `edge_to_js` to pass `interner` into the new helper: change its `symbols` line to:

```rust
        symbols: edge.symbol_flow.as_ref().map(|f| symbol_flow_to_js(f, interner)),
```

- [ ] **Step 4: Run tests and verify they pass**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: all PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/napi/src/get_graph.rs crates/napi/tests/get_graph_tests.rs
git commit -m "feat(napi): map FileEdge.symbol_flow to JsSymbolFlow tagged shape"
```

---

### Task 8: External imports

**Files:**
- Modify: `crates/napi/src/get_graph.rs`
- Modify: `crates/napi/tests/get_graph_tests.rs`

- [ ] **Step 1: Write the failing test**

Append to `crates/napi/tests/get_graph_tests.rs`:

```rust
#[test]
fn get_graph_external_imports_appear_in_external_imports_field() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/app.ts", "import React from 'react';");
    let mut inner = build(&fs, "project", &["project/app.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    assert!(
        app.external_imports.iter().any(|x| x.package == "react"),
        "expected 'react' in external_imports, got {:?}",
        app.external_imports,
    );
    // v1 always sets external rawSpecifier to None.
    let react = app.external_imports.iter().find(|x| x.package == "react").unwrap();
    assert!(react.raw_specifier.is_none());
}
```

- [ ] **Step 2: Watch it fail**

```bash
cargo test -p soll-napi --test get_graph_tests get_graph_external_imports
```

Expected: FAIL — `external_imports` is always empty.

- [ ] **Step 3: Invert the `external_imported_by` index in `build_entries`**

In `crates/napi/src/get_graph.rs`, build a per-file external-imports map once outside the per-node loop, then pass it into `build_one`. The `ImportGraph` exposes `external_imported_by_iter() -> impl Iterator<Item = (&str, &[FileId])>`.

Replace the body of `build_entries`:

```rust
pub fn build_entries(result: &GraphBuildResult) -> Vec<JsFileEntry> {
    let interner = &result.interner;
    let graph = &result.graph;

    // Invert the package→files index into a files→packages index.
    let mut external_by_file: HashMap<soll_core::FileId, Vec<String>> = HashMap::new();
    for (pkg, file_ids) in graph.external_imported_by_iter() {
        for &fid in file_ids {
            external_by_file
                .entry(fid)
                .or_default()
                .push(pkg.to_owned());
        }
    }

    let mut entries: Vec<JsFileEntry> = graph
        .nodes()
        .map(|node| build_one(node, graph, interner, &external_by_file))
        .collect();

    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}
```

Update `build_one` signature + body to accept the map and produce `external_imports`:

```rust
fn build_one(
    node: &FileNode,
    graph: &soll_graph::types::ImportGraph,
    interner: &soll_core::interner::Interner,
    external_by_file: &HashMap<soll_core::FileId, Vec<String>>,
) -> JsFileEntry {
    let mut imports: Vec<JsImportEdge> = graph
        .imports(node.file_id)
        .map(|edge| edge_to_js(edge, graph, interner))
        .collect();

    imports.sort_by(|a, b| {
        a.to.cmp(&b.to).then_with(|| {
            a.raw_specifier
                .as_deref()
                .unwrap_or("")
                .cmp(b.raw_specifier.as_deref().unwrap_or(""))
        })
    });

    let mut external_imports: Vec<JsExternalImport> = external_by_file
        .get(&node.file_id)
        .map(|pkgs| {
            pkgs.iter()
                .map(|p| JsExternalImport {
                    package: p.clone(),
                    raw_specifier: None,
                })
                .collect()
        })
        .unwrap_or_default();
    external_imports.sort_by(|a, b| a.package.cmp(&b.package));

    JsFileEntry {
        path: node.path.as_str().to_owned(),
        annotations: HashMap::new(),       // wired in Task 10
        exports: Vec::<JsExportRecord>::new(), // wired in Task 9
        imports,
        external_imports,
    }
}
```

- [ ] **Step 4: Run tests and verify they pass**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: all PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/napi/src/get_graph.rs crates/napi/tests/get_graph_tests.rs
git commit -m "feat(napi): populate JsFileEntry.externalImports from external_imported_by index"
```

---

### Task 9: Exports + warm-cache fallback

**Files:**
- Modify: `crates/napi/src/get_graph.rs`
- Modify: `crates/napi/src/graph_api.rs`
- Modify: `crates/napi/tests/get_graph_tests.rs`

- [ ] **Step 1: Write failing tests**

Append to `crates/napi/tests/get_graph_tests.rs`:

```rust
#[test]
fn get_graph_local_named_export_appears_on_entry() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lib.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/lib.ts"]);

    let entries = inner.get_graph(None, &fs);
    let lib = entry(&entries, "lib.ts");
    let exp = lib
        .exports
        .iter()
        .find(|e| e.kind == "named")
        .unwrap_or_else(|| panic!("no named export, got {:?}", lib.exports));
    assert!(exp.names.iter().any(|n| n == "x"));
    assert!(exp.source.is_none());
    assert!(!exp.is_type_only);
}

#[test]
fn get_graph_re_export_wildcard_appears_with_source() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/bar.ts", "export const y = 1;");
    fs.add_file("project/foo.ts", "export * from './bar';");
    let mut inner = build(&fs, "project", &["project/foo.ts", "project/bar.ts"]);

    let entries = inner.get_graph(None, &fs);
    let foo = entry(&entries, "foo.ts");
    let exp = foo
        .exports
        .iter()
        .find(|e| e.kind == "reExportWildcard")
        .unwrap_or_else(|| panic!("no wildcard re-export, got {:?}", foo.exports));
    assert_eq!(exp.source.as_deref(), Some("./bar"));
}
```

- [ ] **Step 2: Watch them fail**

```bash
cargo test -p soll-napi --test get_graph_tests get_graph_local_named_export get_graph_re_export_wildcard
```

Expected: FAIL — exports is always empty.

- [ ] **Step 3: Implement exports collection from `parsed_files`**

In `crates/napi/src/get_graph.rs`, change `build_entries` to take `parsed_files` and pass exports through. Add a per-file exports lookup, populate `JsFileEntry.exports`.

Add to imports at the top of the file:

```rust
use soll_core::FileId;
use soll_parser::types::{ExportKind, ExportRecord, ParsedFile};
```

Update `build_entries` to thread `parsed_files`:

```rust
pub fn build_entries(result: &GraphBuildResult) -> Vec<JsFileEntry> {
    let interner = &result.interner;
    let graph = &result.graph;
    let parsed = &result.parsed_files;

    let mut external_by_file: HashMap<FileId, Vec<String>> = HashMap::new();
    for (pkg, file_ids) in graph.external_imported_by_iter() {
        for &fid in file_ids {
            external_by_file.entry(fid).or_default().push(pkg.to_owned());
        }
    }

    let mut entries: Vec<JsFileEntry> = graph
        .nodes()
        .map(|node| build_one(node, graph, interner, &external_by_file, parsed))
        .collect();

    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}
```

Update `build_one` to accept `parsed` and produce exports:

```rust
fn build_one(
    node: &FileNode,
    graph: &soll_graph::types::ImportGraph,
    interner: &soll_core::interner::Interner,
    external_by_file: &HashMap<FileId, Vec<String>>,
    parsed: &HashMap<FileId, ParsedFile>,
) -> JsFileEntry {
    // … imports + external_imports from previous tasks …

    let exports = parsed
        .get(&node.file_id)
        .map(|pf| {
            pf.exports
                .iter()
                .map(|e| export_record_to_js(e, interner))
                .collect()
        })
        .unwrap_or_default();

    JsFileEntry {
        path: node.path.as_str().to_owned(),
        annotations: HashMap::new(),       // wired in Task 10
        exports,
        imports,
        external_imports,
    }
}

fn export_record_to_js(
    record: &ExportRecord,
    interner: &soll_core::interner::Interner,
) -> JsExportRecord {
    let (kind, source) = match &record.kind {
        ExportKind::Named => ("named", None),
        ExportKind::Default => ("default", None),
        ExportKind::ReExportNamed { source } => (
            "reExportNamed",
            Some(interner.resolve(source.0).to_owned()),
        ),
        ExportKind::ReExportWildcard { source } => (
            "reExportWildcard",
            Some(interner.resolve(source.0).to_owned()),
        ),
        ExportKind::ReExportNamespace { source, .. } => (
            "reExportNamespace",
            Some(interner.resolve(source.0).to_owned()),
        ),
    };

    let names = record
        .names
        .iter()
        .map(|n| interner.resolve(n.exported.0).to_owned())
        .collect();

    JsExportRecord {
        kind: kind.to_string(),
        names,
        source,
        is_type_only: record.is_type_only,
    }
}
```

Verified: both `SymbolId(pub InternId)` and `ModuleSpecifier(pub InternId)` are tuple newtypes in `crates/core/src/ids.rs:15,22`; `.0` extracts the `InternId` for `interner.resolve(...)`.

- [ ] **Step 4: Add `napi` Cargo.toml dep on `soll-parser` if not present**

Check `crates/napi/Cargo.toml` `[dependencies]` — if `soll-parser` is not listed, add:

```toml
soll-parser = { path = "../parser" }
```

- [ ] **Step 5: Implement the warm-cache fallback in `SollInner::get_graph`**

In `crates/napi/src/graph_api.rs`, replace the body of `SollInner::get_graph` from Task 5 with the warm-cache trigger:

```rust
    pub fn get_graph(
        &mut self,
        _extras: Option<Vec<String>>,
        vfs: &dyn Vfs,
    ) -> Vec<crate::conversions::JsFileEntry> {
        // Warm-cache builds (graph-cache hit) restore graph + interner but
        // leave parsed_files empty — the live graph doesn't need it. Trigger
        // an empty rebuild to re-populate; the per-file blob cache keeps
        // parser cost minimal on unchanged files.
        if self.result.parsed_files.is_empty() && !self.file_set.is_empty() {
            let _ = self.rebuild(Vec::new(), vfs);
        }
        crate::get_graph::build_entries(&self.result)
    }
```

`extras` handling stays as a placeholder until Task 12 — note the leading underscore on `_extras`.

- [ ] **Step 6: Run tests and verify they pass**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: all PASS.

- [ ] **Step 7: Commit**

```bash
git add crates/napi/Cargo.toml crates/napi/src/get_graph.rs crates/napi/src/graph_api.rs crates/napi/tests/get_graph_tests.rs
git commit -m "feat(napi): collect exports per file with warm-cache rebuild fallback"
```

---

### Task 10: Decoded annotations on each entry

**Files:**
- Modify: `crates/napi/src/get_graph.rs`
- Modify: `crates/napi/tests/get_graph_tests.rs`

- [ ] **Step 1: Write the failing test**

Append to `crates/napi/tests/get_graph_tests.rs`:

```rust
use soll_core::annotations::Annotations;
use soll_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL};

#[test]
fn get_graph_decoded_barrel_annotation_round_trips_to_json_object() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/index.ts"]);

    // Inject a BarrelInfo annotation directly on the node so the test
    // does not depend on the BarrelClassifierReducer firing.
    {
        let result = inner.result_mut_for_test();
        let interner = &mut result.interner;
        let id = soll_core::FileId::new(interner.lookup("index.ts").expect("file in graph"));
        let node = result
            .graph
            .node_mut(id)
            .expect("node present after build");
        let mut anns = Annotations::default();
        anns.set(&BARREL, &BarrelInfo { has_star_export: true });
        node.annotations.merge(anns);
    }

    let entries = inner.get_graph(None, &fs);
    let idx = entry(&entries, "index.ts");
    let val = idx.annotations.get("barrel").expect("barrel decoded");
    assert_eq!(val["hasStarExport"], serde_json::Value::Bool(true));
}
```

If `result_mut_for_test()` does not exist, add it to `SollInner` in `graph_api.rs` under `#[cfg(test)]` (placement explained in Step 2). If you find a more direct path to inject an annotation through public API, prefer that.

- [ ] **Step 2: Add a test-only mutable accessor on `SollInner`**

In `crates/napi/src/graph_api.rs`, append to `impl SollInner`:

```rust
    /// Test-only access to the inner build result so unit tests can attach
    /// annotations or otherwise simulate post-build mutations without
    /// rerunning the full pipeline.
    #[cfg(test)]
    pub fn result_mut_for_test(&mut self) -> &mut soll_graph::facts_pipeline::GraphBuildResult {
        &mut self.result
    }
```

Note: `napi` integration tests (in `crates/napi/tests/`) compile against the crate's public API, not `cfg(test)` items. Promote to `pub(crate)` is not enough — use `#[cfg(any(test, feature = "test-api"))]` if needed, or simpler: drop the `#[cfg(test)]` and add a clearer name. Since this is a deliberate test backdoor, prefer:

```rust
    /// Mutable access to the inner build result. Intended for tests that
    /// need to simulate post-build mutations; not part of the supported
    /// napi surface.
    #[doc(hidden)]
    pub fn result_mut_unstable(&mut self) -> &mut soll_graph::facts_pipeline::GraphBuildResult {
        &mut self.result
    }
```

Update the test in Step 1 to call `result_mut_unstable()` instead of `result_mut_for_test()`.

- [ ] **Step 3: Watch the test fail**

```bash
cargo test -p soll-napi --test get_graph_tests get_graph_decoded_barrel_annotation
```

Expected: FAIL — `annotations` is still an empty map.

- [ ] **Step 4: Wire the annotation decoder**

In `crates/napi/src/get_graph.rs`, replace the `annotations: HashMap::new(),` line in `build_one` with:

```rust
        annotations: soll_annotations_json::decode_annotations(&node.annotations),
```

- [ ] **Step 5: Run tests and verify**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: all PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/napi/src/get_graph.rs crates/napi/src/graph_api.rs crates/napi/tests/get_graph_tests.rs
git commit -m "feat(napi): decode node annotations into JsFileEntry.annotations"
```

---

### Task 11: Synthetic edge marker + sort order

**Files:**
- Modify: `crates/napi/tests/get_graph_tests.rs`

The walker already sorts `imports` by `(to, raw_specifier.unwrap_or(""))` and emits `raw_specifier: None` for synthetic edges (because `FileEdge.raw_specifier` is `None` for them and the walker passes that through). This task verifies via tests; no production code changes expected.

- [ ] **Step 1: Add synthetic-edge and sort tests**

Append to `crates/napi/tests/get_graph_tests.rs`:

```rust
use soll_core::path::RootRelativePath;
use soll_graph::types::{EdgeKind, FileEdge, FileNode};

#[test]
fn get_graph_synthetic_edge_carries_null_raw_specifier() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    fs.add_file("project/b.ts", "export const y = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts", "project/b.ts"]);

    // Inject a synthetic edge a → b directly on the graph.
    {
        let result = inner.result_mut_unstable();
        let interner = &mut result.interner;
        let from = soll_core::FileId::new(interner.lookup("a.ts").unwrap());
        let to = soll_core::FileId::new(interner.lookup("b.ts").unwrap());
        result.graph.add_edge(FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
    }

    let entries = inner.get_graph(None, &fs);
    let a = entry(&entries, "a.ts");
    let synthetic = a
        .imports
        .iter()
        .find(|e| e.to == "b.ts" && e.raw_specifier.is_none())
        .unwrap_or_else(|| panic!("no synthetic edge a→b, got {:?}", a.imports));
    assert!(synthetic.raw_specifier.is_none());
}

#[test]
fn get_graph_entries_are_sorted_by_path() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/z.ts", "export const z = 1;");
    fs.add_file("project/a.ts", "export const a = 1;");
    fs.add_file("project/m.ts", "export const m = 1;");
    let mut inner = build(
        &fs,
        "project",
        &["project/z.ts", "project/a.ts", "project/m.ts"],
    );

    let entries = inner.get_graph(None, &fs);
    let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, vec!["a.ts", "m.ts", "z.ts"]);
}

#[test]
fn get_graph_imports_within_file_are_sorted_by_to_then_raw_specifier() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/c.ts", "export const c = 1;");
    fs.add_file("project/b.ts", "export const b = 1;");
    fs.add_file(
        "project/a.ts",
        "import { c } from './c';\nimport { b } from './b';",
    );
    let mut inner = build(
        &fs,
        "project",
        &["project/a.ts", "project/b.ts", "project/c.ts"],
    );

    let entries = inner.get_graph(None, &fs);
    let a = entry(&entries, "a.ts");
    let tos: Vec<&str> = a.imports.iter().map(|e| e.to.as_str()).collect();
    assert_eq!(tos, vec!["b.ts", "c.ts"]);
}
```

- [ ] **Step 2: Run tests and verify they pass**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: all PASS — no production change needed; sort logic and synthetic-marker behaviour were already correct from Tasks 6 and 8.

- [ ] **Step 3: Commit**

```bash
git add crates/napi/tests/get_graph_tests.rs
git commit -m "test(napi): cover synthetic-edge marker and sort order on getGraph"
```

---

### Task 12: `extras` handling

**Files:**
- Modify: `crates/napi/src/graph_api.rs`
- Modify: `crates/napi/tests/get_graph_tests.rs`

- [ ] **Step 1: Write failing tests for the four `extras` cases + idempotence + path normalisation**

Append to `crates/napi/tests/get_graph_tests.rs`:

```rust
#[test]
fn get_graph_extras_already_in_graph_is_noop() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    let before = inner.get_graph(None, &fs).len();
    let after = inner
        .get_graph(Some(vec!["a.ts".to_string()]), &fs)
        .len();
    assert_eq!(before, after);
}

#[test]
fn get_graph_extras_new_file_triggers_rebuild_and_appears_in_result() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    // Add a file that wasn't in the original include list.
    fs.add_file("project/b.ts", "export const b = 1;");

    let entries = inner.get_graph(Some(vec!["b.ts".to_string()]), &fs);
    assert!(entries.iter().any(|e| e.path == "b.ts"));
}

#[test]
fn get_graph_extras_missing_file_is_silently_dropped() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    let entries = inner.get_graph(Some(vec!["does-not-exist.ts".to_string()]), &fs);
    assert!(!entries.iter().any(|e| e.path == "does-not-exist.ts"));
    assert_eq!(entries.len(), 1, "still just a.ts");
}

#[test]
fn get_graph_is_idempotent_with_no_extras() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    fs.add_file("project/b.ts", "export const b = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts", "project/b.ts"]);

    let first: Vec<String> = inner
        .get_graph(None, &fs)
        .into_iter()
        .map(|e| e.path)
        .collect();
    let second: Vec<String> = inner
        .get_graph(None, &fs)
        .into_iter()
        .map(|e| e.path)
        .collect();
    assert_eq!(first, second);
}

#[test]
fn get_graph_extras_accept_absolute_path() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    fs.add_file("project/c.ts", "export const c = 1;");
    let entries = inner.get_graph(Some(vec!["project/c.ts".to_string()]), &fs);
    // Result paths must always be root-relative regardless of input shape.
    assert!(entries.iter().any(|e| e.path == "c.ts"));
}
```

- [ ] **Step 2: Watch them fail**

```bash
cargo test -p soll-napi --test get_graph_tests get_graph_extras get_graph_is_idempotent
```

Expected: FAIL — `extras` is currently ignored.

- [ ] **Step 3: Implement extras handling in `SollInner::get_graph`**

Replace the body of `SollInner::get_graph` in `crates/napi/src/graph_api.rs`:

```rust
    pub fn get_graph(
        &mut self,
        extras: Option<Vec<String>>,
        vfs: &dyn Vfs,
    ) -> Vec<crate::conversions::JsFileEntry> {
        // Step 0: handle warm-cache builds — re-populate parsed_files if
        // a graph-cache hit left it empty. The per-file blob cache keeps
        // this cheap on unchanged files.
        if self.result.parsed_files.is_empty() && !self.file_set.is_empty() {
            let _ = self.rebuild(Vec::new(), vfs);
        }

        // Step 1: handle extras. Filter to existing-on-disk paths that are
        // not already in the graph, then trigger one rebuild for them.
        if let Some(extras) = extras {
            let new_paths: Vec<std::path::PathBuf> = extras
                .iter()
                .filter_map(|p| {
                    let rel = to_root_relative(p, &self.root);
                    if self.file_set.contains(rel.as_str()) {
                        return None; // already in graph
                    }
                    let abs = self.root.join(&rel);
                    if !vfs.is_file(&abs) {
                        return None; // missing on disk — silently drop
                    }
                    Some(abs)
                })
                .collect();
            if !new_paths.is_empty() {
                let _ = self.rebuild(new_paths, vfs);
            }
        }

        crate::get_graph::build_entries(&self.result)
    }
```

The `to_root_relative` helper already exists in `graph_api.rs` (line ~768) — it handles both absolute and root-relative inputs.

- [ ] **Step 4: Run tests and verify**

```bash
cargo test -p soll-napi --test get_graph_tests
```

Expected: all PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/napi/src/graph_api.rs crates/napi/tests/get_graph_tests.rs
git commit -m "feat(napi): add extras handling to SollInner::get_graph (rebuild on new, drop missing)"
```

---

### Task 13: Expose `Soll::get_graph` via `#[napi]` + TypeScript surface

**Files:**
- Modify: `crates/napi/src/graph_api.rs`
- Modify: `crates/napi/src/index.ts`

- [ ] **Step 1: Add the napi-exported wrapper**

In `crates/napi/src/graph_api.rs`, locate `#[cfg(not(test))] #[napi_derive::napi] impl Soll { ... }` and append (alongside the other `#[napi]` methods):

```rust
    /// Returns the full import graph as an array of per-file entries.
    ///
    /// `extras` is an optional list of file paths (absolute or
    /// root-relative) to force-include. Each is checked on disk; missing
    /// files are silently dropped, files already in the graph are no-ops,
    /// and new files trigger an internal rebuild that mutates the live
    /// graph (subsequent `getAffectedFiles` / `getGraph` calls see them).
    ///
    /// Per-entry payload: `path`, decoded `annotations`, `exports`, file→file
    /// `imports` (with `rawSpecifier`, `kind`, `isTypeOnly`, `symbols`),
    /// and file→external-package `externalImports`.
    #[napi]
    pub fn get_graph(
        &mut self,
        extras: Option<Vec<String>>,
    ) -> napi::Result<Vec<crate::conversions::JsFileEntry>> {
        Ok(self.inner.get_graph(extras, &OsFs))
    }
```

- [ ] **Step 2: Add TypeScript declarations**

In `crates/napi/src/index.ts`, between the existing `ParsedHeader` interface and the `NativeBindings` interface, add:

```ts
/** Symbol-flow info on an import edge. */
export type SymbolFlow =
  | { kind: "wildcard"; names: null | undefined }
  | { kind: "named"; names: string[] }
  | { kind: "fileLevel"; names: null | undefined };

/** A single export declaration on a file entry. */
export interface ExportRecord {
  /**
   * `"named"`, `"default"`, `"reExportNamed"`, `"reExportWildcard"`,
   * or `"reExportNamespace"`.
   */
  kind:
    | "named"
    | "default"
    | "reExportNamed"
    | "reExportWildcard"
    | "reExportNamespace";
  /** Exported binding names visible to importers. */
  names: string[];
  /** Source specifier for re-exports; `null` for local exports. */
  source: string | null;
  /** Whether this is `export type { … }`. */
  isTypeOnly: boolean;
}

/** A single outgoing file→file edge. */
export interface ImportEdge {
  /** Root-relative path of the imported file. */
  to: string;
  /**
   * Raw import specifier as written in source. `null` for synthetic
   * edges (added by reducers, not present in source).
   */
  rawSpecifier: string | null;
  /**
   * `"resolved"`, `"unresolved"`, `"typeOnly"`, `"dynamic"`, or
   * `"sideEffect"`.
   */
  kind: "resolved" | "unresolved" | "typeOnly" | "dynamic" | "sideEffect";
  /** Mirrors FileEdge.is_type_only. */
  isTypeOnly: boolean;
  /** Symbol-level info. `null` when the edge has no symbol-flow record. */
  symbols: SymbolFlow | null;
}

/** A single outgoing file→external-package edge. */
export interface ExternalImport {
  /** Package name (e.g. `"react"`, `"@trpc/server"`). */
  package: string;
  /** Always `null` in v1. */
  rawSpecifier: string | null;
}

/** One per-file payload returned by `getGraph`. */
export interface FileEntry {
  /** Root-relative path of the file. */
  path: string;
  /** Decoded annotations keyed by name. */
  annotations: Record<string, unknown>;
  /** Exports declared by the file. */
  exports: ExportRecord[];
  /** Outgoing file→file edges, sorted by `(to, rawSpecifier)`. */
  imports: ImportEdge[];
  /** Outgoing file→external-package edges, sorted by `(package, rawSpecifier)`. */
  externalImports: ExternalImport[];
}
```

Then extend the `SollInstance` interface (find the existing `enable(name: string): void;` and add below it):

```ts
  /**
   * Returns the full import graph as an array of per-file entries,
   * sorted by path.
   *
   * `extras` is an optional list of file paths (absolute or root-relative)
   * to force-include. Missing files are silently dropped, files already
   * in the graph are no-ops, and new files trigger an internal rebuild
   * that mutates the live graph.
   */
  getGraph(extras?: string[]): FileEntry[];
```

- [ ] **Step 3: Build the napi binary**

```bash
bun run --filter @marginallyuseful/soll-native build
```

Expected: success. The build produces `crates/napi/soll-native.darwin-arm64.node` (or your platform's variant).

- [ ] **Step 4: Smoke-test the JS surface**

Run a quick Node check against the built binding:

```bash
cd crates/napi && node -e "
const { Soll, getGitRoot } = require('./dist/index.js');
const root = getGitRoot();
const soll = new Soll({ root, include: [] });
const graph = soll.getGraph();
console.log('files:', graph.length, 'sample:', graph[0]);
"
```

Expected: prints a non-zero file count and a sample entry. Specifically check that `imports[0]` (if present) has `to`, `rawSpecifier`, `kind`, `isTypeOnly`, `symbols` keys (camelCase confirmed).

- [ ] **Step 5: Commit**

```bash
git add crates/napi/src/graph_api.rs crates/napi/src/index.ts
git commit -m "feat(napi): expose Soll.getGraph via NAPI + TypeScript declarations"
```

---

### Task 14: napi-runtime integration test

**Files:**
- Create: `crates/napi/tests/get_graph_napi_integration_tests.rs`

These tests load the built `.node` binding indirectly. Since napi tests in this crate normally use `SollInner` directly (no napi runtime), the simplest end-to-end check is to add a Rust integration test that builds the graph through `SollInner` and snapshots a deterministic JSON shape. That catches conversion + camelCase + serde issues without needing Node in the test runner.

If the project has a test scaffold for invoking the actual `.node` binary from JS (look under `packages/`), prefer that — but do not block on it.

- [ ] **Step 1: Write a snapshot-style integration test**

Create `crates/napi/tests/get_graph_napi_integration_tests.rs`:

```rust
//! End-to-end integration test: build a small workspace through
//! `SollInner` (which is what the napi-exported `Soll` wraps) and
//! snapshot the JSON shape. Catches conversion + camelCase issues.

use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

#[test]
fn get_graph_end_to_end_json_shape() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lib.ts", "export const x = 1;");
    fs.add_file("project/app.ts", "import { x } from './lib';");

    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec!["project/app.ts".into(), "project/lib.ts".into()],
        base_ref: None,
        config: None,
    };
    let (mut inner, _result) = SollInner::build(input, &fs);
    let entries = inner.get_graph(None, &fs);

    // Serialise via serde_json. Field order is alphabetical for HashMap
    // values (annotations); for structs, declaration order.
    let json = serde_json::to_value(&entries).expect("serialise");

    // Asserting on the full shape catches accidental field renames.
    assert_eq!(json[0]["path"], "app.ts");
    assert_eq!(json[0]["imports"][0]["to"], "lib.ts");
    assert_eq!(json[0]["imports"][0]["kind"], "resolved");
    assert_eq!(json[0]["imports"][0]["rawSpecifier"], "./lib");
    assert_eq!(json[0]["imports"][0]["isTypeOnly"], false);
    assert_eq!(json[1]["path"], "lib.ts");
    assert!(json[1]["exports"].is_array());
    assert!(json[0]["externalImports"].is_array());
}
```

For this to work, the conversion structs must derive `Serialize`. Check `crates/napi/src/conversions.rs` — if `JsFileEntry` etc. don't already derive `Serialize`, add `serde::Serialize` to their derive list (and `#[serde(rename_all = "camelCase")]` so `is_type_only` serialises as `isTypeOnly`).

If the project already uses napi-rs's auto camelCase mapping at the FFI boundary (which doesn't affect `serde_json`), you may need both the napi macro AND the serde rename. Add the derives like:

```rust
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JsImportEdge { ... }
```

- [ ] **Step 2: Run the test, fix derive issues if any**

```bash
cargo test -p soll-napi --test get_graph_napi_integration_tests
```

Expected: PASS. If it fails on `Serialize` not being derived, add it (and the camelCase rename) to all five new types: `JsSymbolFlow`, `JsExportRecord`, `JsImportEdge`, `JsExternalImport`, `JsFileEntry`. Re-run.

- [ ] **Step 3: Commit**

```bash
git add crates/napi/src/conversions.rs crates/napi/tests/get_graph_napi_integration_tests.rs
git commit -m "test(napi): end-to-end snapshot test for getGraph JSON shape"
```

---

### Task 15: Full verification

**Files:**
- None new.

- [ ] **Step 1: Run the full verify pipeline**

```bash
cargo xtask verify
```

Expected: all sequential and parallel checks pass.

If `clippy::redundant_clone` or `clippy::clone_on_copy` fires on the new code, address per CLAUDE.md (prefer borrowing). If the formatter reorders anything, accept the change.

- [ ] **Step 2: Run an affected-set scope check on the new method**

```bash
cargo run --bin soll -- inspect crates/napi/src/get_graph.rs
```

Expected: returns the new file's import neighbourhood as JSON with `imports`/`exports`/`externalImports` populated. This is a sanity check that `soll inspect` (which uses the same shape internals via `cli_inspect`) and our new `getGraph` walk produce mutually consistent data.

- [ ] **Step 3: If verify is clean, no commit needed**

If verify made any local changes (formatter), commit them:

```bash
git status
# if there are changes:
git add -A
git commit -m "chore: cargo fmt / formatter pass"
```

---

## Self-review against the spec

**1. Spec coverage check**

| Spec section | Plan task |
|--------------|-----------|
| Method signature `getGraph(extras?)` | Task 13 |
| Per-file payload (`FileEntry`) | Task 4 (types), Tasks 5–10 (population), Task 13 (TS surface) |
| `path` (root-relative) | Tasks 5, 12 |
| `annotations` (decoded JSON) | Tasks 1–3 (extractor), Task 10 (wiring) |
| `exports` | Task 9 |
| `imports` (file→file edges) | Task 6 |
| `imports.rawSpecifier === null` for synthetic | Task 11 |
| `imports.kind` enum | Task 6 |
| `imports.isTypeOnly` | Task 6 |
| `imports.symbols` tagged shape | Task 4 (type), Task 7 (mapping) |
| `externalImports` | Task 8 |
| Sort: entries by path; imports by `(to, rawSpecifier)`; externalImports by `(package, rawSpecifier)` | Tasks 6, 8, 11 |
| Annotation decoding via shared TypeTag dispatcher | Tasks 1–3, 10 |
| Synthetic-edge marker via `rawSpecifier === null` | Task 11 |
| Behaviour table (extras semantics) | Task 12 |
| Approach A (walk live graph) | Tasks 5–11 (no resolver invocations anywhere) |
| Annotation extractor relocation | Tasks 1–3 (new crate, not soll-core; deviation noted) |
| JS-facing types in `conversions.rs` | Task 4 |
| Conversion logic in `get_graph.rs` | Tasks 5–10 |
| Path normalisation (abs / root-relative) | Task 12 (uses `to_root_relative`, not `WorkspacePath`; deviation noted) |
| Unit tests 1–19 | Tasks 5–12 (full coverage) |
| Integration test through napi `Soll` class | Task 14 |
| Cross-cutting: round-trip tests for relocated extractor | Task 1 (new crate's own tests) |
| Cross-cutting: cli_inspect regression check | Task 3 step 3 (`cargo test -p soll-cli-inspect`) |
| Open question 1 (warm-cache exports) | Resolved at top: empty rebuild fallback. Implemented in Task 9. |
| Open question 2 (symbols shape) | Resolved at top: kind discriminant + optional names. Implemented in Tasks 4, 7. |
| Open question 3 (sort key for synthetic edges) | Resolved at top: `(to, raw_specifier.unwrap_or(""))`. Implemented in Tasks 6, 11. |

No gaps.

**2. Placeholder scan**

Searched for: "TBD", "TODO", "implement later", "fill in details", "appropriate error handling", "similar to Task". None found. Every code step shows the actual code; every command step shows the actual command.

Two places use words like "if X differs, find the equivalent" — those are real bind-points where the implementer must verify a public API on the current branch. Each one names the file to look in and the pattern to grep for. They are not placeholder content.

**3. Type consistency check**

- `JsFileEntry` referenced in: Task 4 (defined), Task 5 (returned by walker), Tasks 6–10 (populated). Same shape throughout.
- `JsImportEdge.symbols: Option<JsSymbolFlow>` — set to `None` in Task 6, populated in Task 7. Consistent.
- `JsExternalImport.raw_specifier: Option<String>` — always `None` per spec; consistent across Tasks 4, 8.
- `SollInner::get_graph(extras: Option<Vec<String>>, vfs: &dyn Vfs) -> Vec<JsFileEntry>` — same signature in Tasks 5, 9, 12.
- `Soll::get_graph(extras: Option<Vec<String>>) -> napi::Result<Vec<JsFileEntry>>` — Task 13 matches the spec.
- TypeScript `getGraph(extras?: string[]): FileEntry[]` — Task 13 matches the spec exactly.

No naming drifts.

---

## Done definition

- `cargo xtask verify` clean.
- `bun run --filter @marginallyuseful/soll-native build` succeeds.
- The smoke test in Task 13 step 4 prints non-empty graph data with camelCase keys.
- All 19+ unit tests in `get_graph_tests.rs` pass.
- The integration test in `get_graph_napi_integration_tests.rs` passes.
- `cli_inspect` tests still pass after the extractor relocation.
