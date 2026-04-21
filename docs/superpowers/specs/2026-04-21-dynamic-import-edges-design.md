# Dynamic import() edges — design

**Issue:** marginallyuseful/soll#48
**Date:** 2026-04-21

## Problem

`ReactLazyCollector` (and `DynamicRequireCollector`) correctly detect dynamic
`import()` expressions and produce `ImportAction::Add` entries. `extract_file_fact`
correctly stores them in `ParsedFile.dynamic_imports`. However, the reducer pipeline
(`execute_inner` in `crates/graph/src/reducer/pipeline.rs`) builds its specifier
work list only from `parsed.imports` and `parsed.exports` — it never iterates
`parsed.dynamic_imports`. No edges are ever created for dynamic imports, so
`soll inspect` and `soll affected` both silently omit them.

## Approach

Fold `dynamic_imports` into `imports` by adding `is_dynamic: bool` to
`ImportRecord`. The pipeline already iterates `parsed.imports`; with the new
field it can create `EdgeKind::Dynamic` edges for dynamic entries instead of
`EdgeKind::Resolved`. No second work list, no new tuple fields.

## Section 1 — Type model

### `crates/parser/src/types.rs`

- Add `is_dynamic: bool` to `ImportRecord`. Default `false`. Dynamic imports have
  no named bindings: `names = vec![]`, `default = None`, `namespace = None`,
  `is_type_only = false`, `is_side_effect = false`.
- Remove `DynamicImportRecord` struct.
- Remove `dynamic_imports: Vec<DynamicImportRecord>` from `ParsedFile`.

### `crates/facts/src/extract.rs`

`ImportAction::Add { span }` handling in all three language paths (TypeScript, PHP,
Rust) changes from:

```rust
parsed.dynamic_imports.push(DynamicImportRecord { specifier, span });
```

to:

```rust
parsed.imports.push(ImportRecord {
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

The `ctx.imports` snapshot passed to collectors is still taken before action
processing, so no collector sees collector-injected dynamic imports. Behavior
is identical to today.

`ImportAction::Remove` uses `parsed.imports.retain(|imp| imp.specifier != specifier)`,
which now also removes dynamic imports with matching specifiers — correct, since a
mocked module should have no edges.

### `crates/facts/src/custom/traits.rs`

Update `ImportAction::Add` docstring to reflect the new destination
(`imports` with `is_dynamic = true` rather than `dynamic_imports`).

## Section 2 — Cache layer

### `crates/store/src/types.rs`

- Add `is_dynamic: bool` with `#[serde(default)]` to `CachedImportRecord`.
- Mark `CachedDynamicImportRecord` `#[deprecated]` — kept for schema
  add-only compatibility.
- Mark `CachedFileFact.dynamic_imports` `#[deprecated]` — kept for the same
  reason. No version bump: old entries are already invalidated by
  `SOLL_SOURCE_HASH` when users upgrade the binary.

### `crates/facts/src/cache_convert.rs`

**Write path (`to_cached`):** serialise `parsed.imports` as-is (dynamic entries
carry `is_dynamic: true`); write `dynamic_imports: vec![]`.

**Read path (`from_cached`, `from_cached_with_path`, `from_cached_with_interner`,
`from_cached_concurrent`):** read `imports` normally — `is_dynamic` deserialises
via `#[serde(default)]` as `false` for old entries (all of which were static).
Ignore the deprecated `dynamic_imports` field. No migration logic needed: old
caches are already invalidated by the source-hash check on upgrade.

Remove the four `convert_dynamic_import_*` helper functions. Add `is_dynamic`
passthrough to `convert_import_to_cached` and all `convert_import_from_cached*`
variants.

## Section 3 — Pipeline

### `crates/graph/src/reducer/pipeline.rs` (`execute_inner`)

No new work list. The existing `parsed.imports` iteration already covers all
entries after the type change. In the edge-creation match arms, use the
`is_dynamic` field to select the edge kind:

```rust
SpecifierResolution::Resolved { file_id } => {
    ctx.graph.add_edge(FileEdge {
        from: from_file_id,
        to: file_id,
        is_type_only,
        kind: if is_dynamic { EdgeKind::Dynamic } else { EdgeKind::Resolved },
        symbol_flow,
    });
}
```

Unresolved specifiers remain `EdgeKind::Unresolved` regardless of `is_dynamic`.
The `ProvisionAvailable` diagnostic for unresolved relative specifiers applies to
dynamic imports too — no special-casing needed.

The work tuple gains one field: `is_dynamic: bool`, extracted from `imp.is_dynamic`.
The tuple becomes `(from_file_id, from_path, spec_id, is_type_only, symbols, span, is_dynamic)`.

## Section 4 — Tests

### Mechanical fixes (~20 files)

- Struct literals constructing `ParsedFile`: remove `dynamic_imports: vec![]`.
- Struct literals constructing `CachedFileFact`: remove `dynamic_imports: vec![]`
  (or keep and populate with the deprecated field — compiler will warn; populate
  with `vec![]` and `#[allow(deprecated)]` where needed).
- Assertions like `parsed.dynamic_imports.is_empty()` become
  `parsed.imports.iter().all(|i| !i.is_dynamic)` or are removed where they simply
  verify that a non-TS parser never produces dynamic records (still true — all
  non-TS parsers produce `ImportRecord` entries with `is_dynamic = false`).

### New test (in `crates/graph/src/reducer/pipeline.rs`)

Build a minimal facts map with:
- File A containing one `ImportRecord { is_dynamic: true, specifier: "b.ts", ... }`
- File B as a graph node

After `execute_inner`, verify the graph has an edge from A → B with
`kind == EdgeKind::Dynamic`.

## Files changed

| File | Change |
|---|---|
| `crates/parser/src/types.rs` | Add `is_dynamic` to `ImportRecord`; remove `DynamicImportRecord` and `dynamic_imports` from `ParsedFile` |
| `crates/store/src/types.rs` | Add `is_dynamic` to `CachedImportRecord`; deprecate `CachedDynamicImportRecord` and `CachedFileFact.dynamic_imports` |
| `crates/facts/src/cache_convert.rs` | Remove dynamic import helpers; add `is_dynamic` passthrough; write `dynamic_imports: vec![]` |
| `crates/facts/src/extract.rs` | `ImportAction::Add` pushes `ImportRecord` with `is_dynamic: true` |
| `crates/facts/src/custom/traits.rs` | Update `ImportAction::Add` docstring |
| `crates/graph/src/reducer/pipeline.rs` | Add `is_dynamic` to work tuple; use `EdgeKind::Dynamic` for resolved dynamic edges |
| ~20 test files | Remove `dynamic_imports` field from struct literals; update assertions |
| `crates/facts/tests/extract_tests.rs` | Update dynamic import assertions |
| `crates/integration-tests/tests/parser_patterns.rs` | Update assertions |
| All parsers (`gha.rs`, `kotlin.rs`, `php.rs`, `rust.rs`, `ts_parser.rs`) | Remove `dynamic_imports: vec![]` from `ParsedFile` literals |
