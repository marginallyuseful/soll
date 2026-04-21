# Dynamic Import Edges Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make `soll inspect` and `soll affected` include dynamic `import()` edges by folding `dynamic_imports` into `imports` with an `is_dynamic: bool` flag on `ImportRecord`.

**Architecture:** `DynamicImportRecord` is removed. `ImportRecord` gains `is_dynamic: bool`. The pipeline already iterates `parsed.imports` — after the merge it automatically creates edges for dynamic entries. Resolved dynamic imports produce `EdgeKind::Dynamic` edges; unresolved ones produce `EdgeKind::Unresolved` as before. The cache layer adds `is_dynamic` with `#[serde(default)]` for backwards compatibility; the old `dynamic_imports` field is deprecated but kept for schema add-only compat.

**Tech Stack:** Rust, serde, tree-sitter, oxc, postcard

**Spec:** `docs/superpowers/specs/2026-04-21-dynamic-import-edges-design.md`

---

### Task 1: Add `is_dynamic` to `ImportRecord` and remove `DynamicImportRecord`

**Files:**
- Modify: `crates/parser/src/types.rs`

- [ ] **Step 1: Write the failing test**

Add a test to `crates/parser/tests/types_tests.rs` that constructs an `ImportRecord` with `is_dynamic: true` and asserts the field value:

```rust
#[test]
fn import_record_supports_is_dynamic_field() {
    use soll_core::{Interner, ModuleSpecifier, Span, SymbolId};
    use soll_parser::types::ImportRecord;

    let mut interner = Interner::new();
    let spec = ModuleSpecifier::new(interner.intern("./lazy"));

    let rec = ImportRecord {
        specifier: spec,
        names: vec![],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: false,
        is_dynamic: true,
        span: Span { start: 0, end: 10 },
    };

    assert!(rec.is_dynamic);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo xtask verify --filter import_record_supports_is_dynamic`
Expected: FAIL — `ImportRecord` has no field `is_dynamic`

- [ ] **Step 3: Add `is_dynamic` to `ImportRecord`**

In `crates/parser/src/types.rs`, add `pub is_dynamic: bool` to `ImportRecord` after `is_side_effect`. Update the struct docblock to mention the new field. Then remove the `DynamicImportRecord` struct and the `dynamic_imports` field from `ParsedFile`.

The `ImportRecord` struct becomes:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRecord {
    pub specifier: ModuleSpecifier,
    pub names: Vec<ImportedName>,
    pub default: Option<SymbolId>,
    pub namespace: Option<SymbolId>,
    pub is_type_only: bool,
    pub is_side_effect: bool,
    /// Whether this import came from a dynamic `import()` expression.
    ///
    /// Dynamic imports have no named bindings: `names` is empty, `default`
    /// and `namespace` are `None`, `is_type_only` and `is_side_effect` are
    /// `false`. The pipeline uses this flag to select `EdgeKind::Dynamic`
    /// when creating graph edges.
    pub is_dynamic: bool,
    pub span: Span,
}
```

Remove:
```rust
// DELETE the entire DynamicImportRecord struct
// DELETE `dynamic_imports: Vec<DynamicImportRecord>` from ParsedFile
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo xtask verify --filter import_record_supports_is_dynamic`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/parser/src/types.rs crates/parser/tests/types_tests.rs
git commit -m "feat: add is_dynamic to ImportRecord, remove DynamicImportRecord"
```

---

### Task 2: Fix all `ParsedFile` construction sites (parsers and tests)

**Files:**
- Modify: `crates/parser/src/ts_parser.rs`
- Modify: `crates/parser/src/rust.rs`
- Modify: `crates/parser/src/kotlin.rs`
- Modify: `crates/parser/src/php.rs`
- Modify: `crates/parser/src/gha.rs`
- Modify: All test files constructing `ParsedFile` or `ImportRecord` (see grep results for `dynamic_imports: vec![]` and `DynamicImportRecord`)

This is a mechanical task: remove every `dynamic_imports: vec![]` field from `ParsedFile` struct literals and add `is_dynamic: false` to every `ImportRecord` struct literal that doesn't already have it. No new tests — this is making the existing compilation work.

- [ ] **Step 1: Fix parser source files**

In each parser file (`ts_parser.rs`, `rust.rs`, `kotlin.rs`, `php.rs`, `gha.rs`):
- Remove `dynamic_imports: vec![]` from every `ParsedFile { ... }` literal
- Add `is_dynamic: false` to every `ImportRecord { ... }` literal

In `ts_parser.rs` line 112: remove `dynamic_imports: Vec::new()`.

In `rust.rs` line 422: remove `dynamic_imports: vec![]`.

In `kotlin.rs` line 112: remove `dynamic_imports: vec![]`.

In `php.rs` line 130: remove `dynamic_imports: Vec::new()`.

In `gha.rs` lines 110, 197, 225, 313: remove `dynamic_imports: vec![]`.

- [ ] **Step 2: Fix test files**

For every test file that constructs a `ParsedFile`:
- Remove `dynamic_imports: vec![]` (or `dynamic_imports: vec![DynamicImportRecord { ... }]`)
- When a test previously put entries in `dynamic_imports`, move them to `imports` as `ImportRecord { is_dynamic: true, ... }`
- Add `is_dynamic: false` to all `ImportRecord` literals that don't already have it

Files to fix (from grep results):
- `crates/parser/tests/types_tests.rs`
- `crates/parser/tests/tsx_tests.rs`
- `crates/parser/tests/scaffold_tests.rs`
- `crates/parser/tests/rust_use_tests.rs`
- `crates/parser/tests/php_lexer_tests.rs`
- `crates/parser/tests/php_import_tests.rs`
- `crates/parser/tests/language_parser_trait_tests.rs`
- `crates/parser/tests/kotlin_parser_tests.rs`
- `crates/parser/tests/import_tests.rs`
- `crates/parser/tests/import_parser_tests.rs`
- `crates/store/tests/types_tests.rs`
- `crates/store/tests/pack_tests.rs`
- `crates/store/tests/git_cache_tests.rs`
- `crates/store/tests/gc_tests.rs`
- `crates/store/tests/blob_store_tests.rs`
- `crates/facts/tests/types_tests.rs`
- `crates/facts/tests/root_relative_interning_tests.rs`
- `crates/facts/tests/persisted_interner_tests.rs`
- `crates/facts/tests/fact_collector_tests.rs`
- `crates/facts/tests/fact_annotation_tests.rs`
- `crates/facts/tests/extract_tests.rs`
- `crates/facts/tests/data_file_collector_tests.rs`
- `crates/facts/tests/collection_tests.rs`
- `crates/facts/tests/cache_convert_tests.rs`
- `crates/graph/tests/vitest_workspace_reducer_tests.rs`
- `crates/graph/tests/vitest_config_reducer_tests.rs`
- `crates/graph/tests/rust_reducer_tests.rs`
- `crates/graph/tests/php_reducer_tests.rs`
- `crates/graph/tests/jest_config_reducer_tests.rs`
- `crates/graph/tests/bun_config_reducer_tests.rs`
- `crates/resolver/tests/barrel_tests.rs`
- `crates/resolver/tests/kotlin_index_tests.rs`
- `crates/resolver/tests/php_resolver_tests.rs`
- `crates/integration-tests/tests/parser_patterns.rs`
- `crates/plugin/src/builtins/generated/reducer.rs`

- [ ] **Step 3: Fix `extract.rs` — change `ImportAction::Add` to push `ImportRecord` with `is_dynamic: true`**

In `crates/facts/src/extract.rs`, every `ImportAction::Add` arm currently does:

```rust
parsed.dynamic_imports.push(soll_parser::types::DynamicImportRecord { specifier, span });
```

Change all four instances (TypeScript, PHP, Rust, data_file) to:

```rust
parsed.imports.push(soll_parser::types::ImportRecord {
    specifier,
    names: vec![],
    default: None,
    namespace: None,
    is_type_only: false,
    is_side_effect: false,
    is_dynamic: true,
    span,
});
```

- [ ] **Step 4: Fix `collection.rs` — remove `table_remap_dynamic_import` and its call**

In `crates/facts/src/collection.rs`:
- Remove the `table_remap_dynamic_import` function (line ~883)
- Remove the `for rec in &mut parsed.dynamic_imports` loop in `table_remap_parsed_file` (lines ~897-898)
- Add `rec.is_dynamic` passthrough in `table_remap_import_record` (no-op — bools don't contain InternIds, but verify the function doesn't need changes)

- [ ] **Step 5: Fix `traits.rs` docstring**

In `crates/facts/src/custom/traits.rs`, update the `ImportAction::Add` docstring from:

```
/// The specifier is appended to `ParsedFile.dynamic_imports` so the
/// graph builder treats it as a real import.
```

to:

```
/// The specifier is appended to `ParsedFile.imports` with
/// `is_dynamic = true` so the graph builder creates an
/// `EdgeKind::Dynamic` edge for it.
```

- [ ] **Step 6: Fix collector files that reference `DynamicImportRecord`**

In `crates/facts/src/custom/react_lazy.rs` and `crates/facts/src/custom/dynamic_require.rs`: these collectors return `ImportAction::Add` which is handled in `extract.rs`. They don't construct `DynamicImportRecord` directly. Verify they compile — they should need no changes.

- [ ] **Step 7: Run full verify**

Run: `cargo xtask verify`
Expected: PASS — all existing tests compile and pass with the new type model

- [ ] **Step 8: Commit**

```bash
git add -A
git commit -m "refactor: fold dynamic_imports into imports across all construction sites"
```

---

### Task 3: Add `is_dynamic` to `CachedImportRecord` and deprecate `CachedDynamicImportRecord`

**Files:**
- Modify: `crates/store/src/types.rs`

- [ ] **Step 1: Write the failing test**

Add to `crates/store/tests/types_tests.rs`:

```rust
#[test]
fn cached_import_record_supports_is_dynamic_with_serde_default() {
    use soll_store::types::{CachedImportRecord, CachedSpan};

    // Simulate deserializing an old cache entry without is_dynamic
    let json = r#"{
        "specifier": "./foo",
        "names": [],
        "default": null,
        "namespace": null,
        "is_type_only": false,
        "is_side_effect": false,
        "span": { "start": 0, "end": 10 }
    }"#;
    let rec: CachedImportRecord = serde_json::from_str(json).unwrap();
    assert!(!rec.is_dynamic, "is_dynamic should default to false for old entries");

    // New entry with is_dynamic: true
    let json_new = r#"{
        "specifier": "./lazy",
        "names": [],
        "default": null,
        "namespace": null,
        "is_type_only": false,
        "is_side_effect": false,
        "is_dynamic": true,
        "span": { "start": 0, "end": 10 }
    }"#;
    let rec_new: CachedImportRecord = serde_json::from_str(json_new).unwrap();
    assert!(rec_new.is_dynamic);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo xtask verify --filter cached_import_record_supports_is_dynamic`
Expected: FAIL — `is_dynamic` field doesn't exist

- [ ] **Step 3: Add `is_dynamic` to `CachedImportRecord`, deprecate `CachedDynamicImportRecord`**

In `crates/store/src/types.rs`:

Add to `CachedImportRecord`:
```rust
/// Whether this import came from a dynamic `import()` expression.
///
/// Defaults to `false` via `#[serde(default)]` for backwards compatibility
/// with cache entries written before dynamic imports were unified.
#[serde(default)]
pub is_dynamic: bool,
```

Mark `CachedDynamicImportRecord` and `CachedFileFact::dynamic_imports` as deprecated:
```rust
#[deprecated(note = "Dynamic imports are now stored as ImportRecord with is_dynamic=true. Kept for schema add-only compatibility.")]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedDynamicImportRecord { ... }
```

Add `#[allow(deprecated)]` on `CachedFileFact` struct.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo xtask verify --filter cached_import_record_supports_is_dynamic`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/store/src/types.rs crates/store/tests/types_tests.rs
git commit -m "feat: add is_dynamic to CachedImportRecord, deprecate CachedDynamicImportRecord"
```

---

### Task 4: Update cache conversion layer

**Files:**
- Modify: `crates/facts/src/cache_convert.rs`

- [ ] **Step 1: Write the failing test**

Add to `crates/facts/tests/cache_convert_tests.rs`:

```rust
#[test]
fn dynamic_import_round_trips_as_import_with_is_dynamic() {
    use soll_core::annotations::Annotations;
    use soll_core::category::{FileCategory, Language};
    use soll_core::interner::Interner;
    use soll_core::path::RootRelativePath;
    use soll_core::{FileId, ModuleSpecifier, Span};
    use soll_facts::cache_convert::{from_cached, to_cached};
    use soll_facts::types::{ContentHash, FileFact};
    use soll_parser::types::{ImportRecord, ParsedFile};

    let mut interner = Interner::new();
    let file_id = FileId::new(interner.intern("dyn.ts"));
    let spec = ModuleSpecifier::new(interner.intern("./lazy"));

    let fact = FileFact {
        file_id,
        path: RootRelativePath::new("dyn.ts"),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash([0; 8]),
        parsed: ParsedFile {
            file_id,
            imports: vec![ImportRecord {
                specifier: spec,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: true,
                span: Span { start: 0, end: 20 },
            }],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    };

    let cached = to_cached(&fact, &interner, &[0u8; 8]);

    // The dynamic import should be in imports with is_dynamic: true
    assert_eq!(cached.imports.len(), 1);
    assert!(cached.imports[0].is_dynamic);
    assert_eq!(cached.imports[0].specifier, "./lazy");
    // dynamic_imports should be empty
    #[allow(deprecated)]
    let dyn_len = cached.dynamic_imports.len();
    assert_eq!(dyn_len, 0);

    // Round-trip
    let mut fresh = Interner::new();
    let restored = from_cached(&cached, &mut fresh);
    assert_eq!(restored.parsed.imports.len(), 1);
    assert!(restored.parsed.imports[0].is_dynamic);
    assert_eq!(
        fresh.resolve(restored.parsed.imports[0].specifier.0),
        "./lazy"
    );
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo xtask verify --filter dynamic_import_round_trips_as_import_with_is_dynamic`
Expected: FAIL

- [ ] **Step 3: Update cache conversion functions**

In `crates/facts/src/cache_convert.rs`:

**Write path (`to_cached`):** Add `is_dynamic` passthrough to `convert_import_to_cached`. Remove the `dynamic_imports` iteration — write `dynamic_imports: vec![]` (with `#[allow(deprecated)]` on the `CachedFileFact` literal).

**Read path (`from_cached`, `from_cached_with_path`, `from_cached_with_interner`, `from_cached_concurrent`):** Add `is_dynamic` passthrough to all `convert_import_from_cached*` functions. Remove the `dynamic_imports` iteration from all four `from_cached*` functions (just drop the field or ignore it). `is_dynamic` deserializes via `#[serde(default)]` as `false` for old entries.

**Remove** the four `convert_dynamic_import_*` helper functions:
- `convert_dynamic_import_to_cached`
- `convert_dynamic_import_from_cached`
- `convert_dynamic_import_from_cached_with_interner`
- `convert_dynamic_import_from_cached_concurrent`

**Remove** the `DynamicImportRecord` import and `CachedDynamicImportRecord` import.

In `convert_import_to_cached`, add:
```rust
is_dynamic: imp.is_dynamic,
```

In all `convert_import_from_cached*` variants, add:
```rust
is_dynamic: imp.is_dynamic,
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo xtask verify --filter dynamic_import_round_trips_as_import_with_is_dynamic`
Expected: PASS

- [ ] **Step 5: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add crates/facts/src/cache_convert.rs crates/facts/tests/cache_convert_tests.rs
git commit -m "refactor: update cache conversion for unified dynamic imports"
```

---

### Task 5: Pipeline creates `EdgeKind::Dynamic` for dynamic imports

**Files:**
- Modify: `crates/graph/src/reducer/pipeline.rs`

- [ ] **Step 1: Write the failing test**

Add a new test file `crates/graph/tests/dynamic_edge_tests.rs`:

```rust
//! Tests that the pipeline creates EdgeKind::Dynamic edges for dynamic imports.

use soll_core::annotations::Annotations;
use soll_core::category::{FileCategory, Language};
use soll_core::interner::Interner;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, MemoryFs, ModuleSpecifier, Span, Vfs};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::ExactMatch;
use soll_graph::reducer::pipeline::Pipeline;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};
use soll_parser::types::{ImportRecord, ParsedFile};
use std::path::PathBuf;

#[test]
fn pipeline_creates_dynamic_edge_for_is_dynamic_import() {
    let mut interner = Interner::new();

    let a_path = "src/a.ts";
    let b_path = "src/b.ts";
    let a_id = FileId::new(interner.intern(a_path));
    let b_id = FileId::new(interner.intern(b_path));
    let b_spec = ModuleSpecifier::new(interner.intern("./b"));

    let fact_a = FileFact {
        file_id: a_id,
        path: RootRelativePath::new(a_path),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash([1; 8]),
        parsed: ParsedFile {
            file_id: a_id,
            imports: vec![ImportRecord {
                specifier: b_spec,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: true,
                span: Span { start: 0, end: 20 },
            }],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    };

    let fact_b = FileFact {
        file_id: b_id,
        path: RootRelativePath::new(b_path),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash([2; 8]),
        parsed: ParsedFile {
            file_id: b_id,
            imports: vec![],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    };

    let mut facts = FactsMap::new();
    facts.insert(a_id, fact_a);
    facts.insert(b_id, fact_b);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: a_id,
        path: RootRelativePath::new(a_path),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: b_id,
        path: RootRelativePath::new(b_path),
        annotations: Annotations::new(),
    });

    let root = PathBuf::from("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/a.ts", "import('./b')");
    fs.add_file("/project/src/b.ts", "export {}");
    let mut diagnostics = DiagnosticBag::new();

    let pipeline = Pipeline::new().add_specifier_reducer(ExactMatch);

    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        root: &root,
        vfs: &fs,
        diagnostics: &mut diagnostics,
        config: None,
    };

    pipeline.execute(&mut ctx, None);

    // Verify edge from a -> b exists with EdgeKind::Dynamic
    let edges: Vec<_> = graph.imports(a_id).collect();
    assert_eq!(edges.len(), 1, "expected exactly one edge from a");
    assert_eq!(edges[0].to, b_id);
    assert_eq!(edges[0].kind, EdgeKind::Dynamic, "edge should be Dynamic for is_dynamic import");
}

#[test]
fn pipeline_creates_resolved_edge_for_static_import() {
    let mut interner = Interner::new();

    let a_path = "src/a.ts";
    let b_path = "src/b.ts";
    let a_id = FileId::new(interner.intern(a_path));
    let b_id = FileId::new(interner.intern(b_path));
    let b_spec = ModuleSpecifier::new(interner.intern("./b"));

    let fact_a = FileFact {
        file_id: a_id,
        path: RootRelativePath::new(a_path),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash([1; 8]),
        parsed: ParsedFile {
            file_id: a_id,
            imports: vec![ImportRecord {
                specifier: b_spec,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: false,
                span: Span { start: 0, end: 20 },
            }],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    };

    let fact_b = FileFact {
        file_id: b_id,
        path: RootRelativePath::new(b_path),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash([2; 8]),
        parsed: ParsedFile {
            file_id: b_id,
            imports: vec![],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    };

    let mut facts = FactsMap::new();
    facts.insert(a_id, fact_a);
    facts.insert(b_id, fact_b);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: a_id,
        path: RootRelativePath::new(a_path),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: b_id,
        path: RootRelativePath::new(b_path),
        annotations: Annotations::new(),
    });

    let root = PathBuf::from("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/a.ts", "import './b'");
    fs.add_file("/project/src/b.ts", "export {}");
    let mut diagnostics = DiagnosticBag::new();

    let pipeline = Pipeline::new().add_specifier_reducer(ExactMatch);

    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        root: &root,
        vfs: &fs,
        diagnostics: &mut diagnostics,
        config: None,
    };

    pipeline.execute(&mut ctx, None);

    let edges: Vec<_> = graph.imports(a_id).collect();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].to, b_id);
    assert_eq!(edges[0].kind, EdgeKind::Resolved, "edge should be Resolved for static import");
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo xtask verify --filter pipeline_creates_dynamic_edge`
Expected: FAIL — pipeline doesn't thread `is_dynamic` through to edge creation

- [ ] **Step 3: Thread `is_dynamic` through the pipeline work tuple**

In `crates/graph/src/reducer/pipeline.rs`, modify `execute_inner`:

The import work list tuple currently is:
```rust
(from_file_id, from_path, spec_id, is_type_only, symbols, span)
```

Add `is_dynamic` as a 7th field extracted from `imp.is_dynamic`:
```rust
(from_file_id, from_path, spec_id, is_type_only, symbols, span, imp.is_dynamic)
```

The re-export work list always sets `is_dynamic: false` (re-exports are never dynamic).

In the `resolved_work` map, pass through `is_dynamic`.

In the resolve loop destructuring, add `is_dynamic`:
```rust
for (from_file_id, from_path, specifier, is_type_only, symbols, span, is_dynamic) in resolved_work {
```

In the `SpecifierResolution::Resolved` match arm, change:
```rust
kind: EdgeKind::Resolved,
```
to:
```rust
kind: if is_dynamic { EdgeKind::Dynamic } else { EdgeKind::Resolved },
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo xtask verify --filter pipeline_creates_dynamic_edge`
Expected: PASS

- [ ] **Step 5: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add crates/graph/src/reducer/pipeline.rs crates/graph/tests/dynamic_edge_tests.rs
git commit -m "feat: pipeline creates EdgeKind::Dynamic for is_dynamic imports"
```

---

### Task 6: Update `integration-tests` assertion and final verify

**Files:**
- Modify: `crates/integration-tests/tests/parser_patterns.rs`

- [ ] **Step 1: Update the dynamic imports assertion**

In `crates/integration-tests/tests/parser_patterns.rs` around line 147, change:

```rust
assert!(
    result.parsed.dynamic_imports.is_empty(),
    "lightweight parser should not extract dynamic imports"
);
```

to:

```rust
assert!(
    !result.parsed.imports.iter().any(|i| i.is_dynamic),
    "lightweight parser should not extract dynamic imports"
);
```

- [ ] **Step 2: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 3: Commit**

```bash
git add crates/integration-tests/tests/parser_patterns.rs
git commit -m "fix: update integration test dynamic import assertion"
```

---

### Task 7: Remove stale `DynamicImportRecord` imports from `collection.rs`

**Files:**
- Modify: `crates/facts/src/collection.rs`

- [ ] **Step 1: Clean up unused import**

In `crates/facts/src/collection.rs` line ~40, the import list includes `DynamicImportRecord`. Remove it since the type no longer exists.

Also verify that the `use soll_parser::types::{...}` import list in `crates/facts/src/cache_convert.rs` no longer references `DynamicImportRecord` and `use soll_store::types::{...}` no longer references `CachedDynamicImportRecord`.

- [ ] **Step 2: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 3: Commit**

```bash
git add crates/facts/src/collection.rs crates/facts/src/cache_convert.rs
git commit -m "chore: remove stale DynamicImportRecord imports"
```
