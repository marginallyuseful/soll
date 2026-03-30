# Fix namespace re-exports (Bug 3) + wildcard export patterns (Bug 4)

## Context

Oracle comparison shows 3121 remaining missing edges. Two bugs account for ~2100:

- **Bug 3 (~500 edges, effect-ts):** `export * as Foo from "./Foo.js"` produces a tree-sitter `namespace_export` node, but `extract_reexport()` only checks for raw `*` children. The namespace export is silently dropped.
- **Bug 4 (~1600 edges, effect-ts):** Package.json wildcard exports (`"./*": "./src/*.ts"`) aren't resolved — `resolve_exports_value()` does exact key lookup only.

## Tasks

### Task 1: Add `ReExportNamespace` variant and parser tests (RED)

Add the new `ExportKind::ReExportNamespace` variant to `crates/parser/src/types.rs` and write failing tests in `crates/parser/tests/export_tests.rs` that assert `export * as Foo from './module'` produces a `ReExportNamespace` record. Tests should fail (RED) because the parser doesn't detect `namespace_export` nodes yet.

### Task 2: Implement namespace re-export parsing (GREEN)

In `crates/parser/src/typescript.rs`, modify `extract_reexport()` to detect `namespace_export` child nodes before the `has_wildcard` check. Extract the namespace identifier and source specifier, return `ExportKind::ReExportNamespace`. Update graph builder match arm in `crates/graph/src/build.rs`. All tests pass (GREEN).

### Task 3: Add wildcard export pattern tests (RED)

Write failing tests in `crates/resolver/tests/package_json_tests.rs` for `resolve_export()` and `resolve_export_types_only()` with wildcard pattern keys (`"./*": "./src/*.ts"`). Tests should fail (RED) because pattern matching is not implemented.

### Task 4: Implement wildcard export pattern matching (GREEN)

Add `match_exports_pattern()` and `substitute_pattern()` helpers to `crates/resolver/src/types.rs`. Change `resolve_exports_value()` and `resolve_exports_types_only()` return types from `Option<&str>` to `Option<String>`. After exact key lookup fails, try pattern keys sorted by specificity. All tests pass (GREEN).

### Task 5: Oracle verification and report update

Run `cargo xtask verify`, re-run oracle on effect-ts and radix-ui, update `docs/reports/2026-03-29-oracle.md`.

## Bug 3: Namespace re-export parsing

### Files to modify

1. **`crates/parser/src/types.rs`** — Add `ReExportNamespace` variant to `ExportKind`
2. **`crates/parser/src/typescript.rs`** — Detect `namespace_export` node in `extract_reexport()`
3. **`crates/graph/src/build.rs`** — Add `ReExportNamespace` to match arm
4. **`crates/parser/tests/export_tests.rs`** — Add tests

### Implementation

**types.rs:** Add new variant:
```rust
/// `export * as Foo from './mod'` — namespace re-export binding.
ReExportNamespace { source: ModuleSpecifier, namespace: SymbolId },
```

**typescript.rs (`extract_reexport`, line 358-399):** Before the `has_wildcard` check, detect `namespace_export`:
```rust
// Check for namespace re-export: export * as Foo from 'x'
let ns_export = children.iter().find(|c| c.kind() == "namespace_export");
if let Some(ns_node) = ns_export {
    let mut inner = ns_node.walk();
    let ns_name = ns_node.children(&mut inner)
        .find(|c| c.kind() == "identifier")
        .map(|c| &source[c.byte_range()]);
    if let Some(name) = ns_name {
        return Some(ExportRecord {
            kind: ExportKind::ReExportNamespace {
                source: source_specifier,
                namespace: SymbolId::new(interner.intern(name)),
            },
            names: vec![],
            is_type_only,
            span,
        });
    }
}
```

Note: `find_import_source(node, source)` on the `export_statement` should still find the string child, since according to the tree-sitter grammar `namespace_export` can contain a string child but the source string could also be a sibling of `namespace_export` at the `export_statement` level. This needs verification during implementation — if `find_import_source` doesn't find it, we may need to also check inside the `namespace_export` node.

**build.rs:** Extend the match arm (line ~118):
```rust
ExportKind::ReExportNamed { source }
| ExportKind::ReExportWildcard { source }
| ExportKind::ReExportNamespace { source, .. } => { ... }
```

### Tests (`export_tests.rs`)

1. `namespace_reexport` — `export * as Foo from './module'` → `ReExportNamespace` with namespace="Foo", source="./module"
2. `namespace_reexport_type_only` — `export type * as Foo from './module'` → `is_type_only=true`
3. `namespace_reexport_multiple` — two namespace re-exports → 2 records

## Bug 4: Wildcard export pattern resolution

### Files to modify

1. **`crates/resolver/src/types.rs`** — Add pattern matching to `resolve_exports_value()` and `resolve_exports_types_only()`
2. **`crates/resolver/tests/package_json_tests.rs`** — Add wildcard pattern tests

### Implementation

**types.rs:** Add a helper function:

```rust
/// Matches a subpath against an exports pattern key containing `*`.
///
/// Returns the portion of `subpath` that matches the `*` wildcard, or `None`
/// if the pattern doesn't match. Only one `*` per key is supported (per Node.js spec).
fn match_exports_pattern<'a>(pattern_key: &str, subpath: &'a str) -> Option<&'a str> {
    let star_pos = pattern_key.find('*')?;
    let prefix = &pattern_key[..star_pos];
    let suffix = &pattern_key[star_pos + 1..];
    let rest = subpath.strip_prefix(prefix)?;
    let matched = rest.strip_suffix(suffix)?;
    // Reject if matched portion contains another path separator that doesn't
    // align with the pattern (empty match is OK).
    Some(matched)
}
```

Add a helper to substitute the matched wildcard:
```rust
/// Substitutes `*` in a pattern value with the matched wildcard portion.
fn substitute_pattern(value: &str, matched: &str) -> String {
    value.replacen('*', matched, 1)
}
```

Modify `resolve_exports_value()` — after exact key lookup fails, try pattern keys:
```rust
ExportsField::Map(map) => {
    // 1. Try exact key match
    if let Some(entry) = map.get(subpath) {
        return resolve_to_string(entry);
    }
    // 2. Try pattern keys (keys containing *)
    // Sort by specificity: longest prefix first
    let mut patterns: Vec<_> = map.keys()
        .filter(|k| k.contains('*'))
        .collect();
    patterns.sort_by(|a, b| b.len().cmp(&a.len()));
    for pattern_key in patterns {
        if let Some(matched) = match_exports_pattern(pattern_key, subpath) {
            if let Some(entry) = map.get(pattern_key.as_str()) {
                if let Some(value) = resolve_to_string(entry) {
                    return Some(/* need owned string */);
                }
            }
        }
    }
    None
}
```

**Ownership challenge:** `resolve_exports_value` returns `Option<&'a str>` (borrowed from the field). But pattern substitution produces an owned `String`. Two options:

**Option A:** Change return type to `Option<String>` (breaking change, affects all callers).

**Option B:** Add separate `resolve_exports_value_pattern()` that returns `Option<String>`, call it as fallback after the exact-match function.

I recommend **Option A** — change both functions to return `Option<String>`. The callers (`resolve_export`, `resolve_export_types_only`, `entry_point`) already convert to `String` or only need the value temporarily. This is a clean API change.

Similarly update `resolve_exports_types_only()` with the same pattern matching fallback.

### Tests (`package_json_tests.rs`)

1. `package_json_resolve_export_wildcard_simple` — `"./*": "./src/*.ts"` with `./Chat` → `./src/Chat.ts`
2. `package_json_resolve_export_wildcard_nested` — `"./features/*": "./src/features/*.ts"` with `./features/auth` → `./src/features/auth.ts`
3. `package_json_resolve_export_exact_beats_wildcard` — exact key `./utils` preferred over `"./*"` pattern
4. `package_json_resolve_export_wildcard_conditional` — `"./*": { "types": "./src/*.ts", "import": "./dist/*.mjs" }` with `./Chat` → `./src/Chat.ts` (via types condition)
5. `package_json_resolve_export_wildcard_no_match` — `"./features/*": "..."` doesn't match `./other/thing`
6. `package_json_resolve_export_types_only_wildcard` — `resolve_export_types_only()` with wildcard pattern
7. `package_json_resolve_export_wildcard_null_exclusion` — `"./internal/*": null` returns `None`

## Verification

1. `cargo xtask verify` — all tests pass (including new tests)
2. Re-run oracle on effect-ts — expect significant reduction from 2114 missing edges
3. Re-run oracle on radix-ui — expect continued 0 missing
4. Update `docs/reports/2026-03-29-oracle.md` with new numbers
