# Brief: Pre-built Extension Resolution Index

## Problem

`ExtensionProbeReducer` takes ~146ms on personio-web (70K files). For each import specifier, it probes 5-6 extensions against the `FxHashSet<String>` file set:

```
./foo → try foo.ts, foo.tsx, foo.d.ts, foo/index.ts, foo/index.tsx
```

With ~700K specifier resolutions × 5 probes each = 3.5M HashSet lookups at ~40ns = ~140ms. Most of these are wasted — only 1 of the 5 probes succeeds.

## Design

Pre-build a `FxHashMap<String, String>` that maps extensionless stems to their resolved paths. Built once from the discovery file list, it collapses 5 probes into 1 lookup.

### Index construction

From the existing `file_set: FxHashSet<String>`, build:

```rust
fn build_extension_index(file_set: &FxHashSet<String>) -> FxHashMap<String, String> {
    let mut map = FxHashMap::with_capacity_and_hasher(file_set.len(), Default::default());
    for path in file_set {
        // "src/foo.ts" → key "src/foo", value "src/foo.ts"
        // Priority matches probe order: .ts wins over .tsx over .d.ts
        for ext in TYPESCRIPT_EXTENSIONS {
            if let Some(stem) = path.strip_suffix(ext) {
                map.entry(stem.to_owned()).or_insert_with(|| path.clone());
                break;
            }
        }
        // "src/utils/index.ts" → key "src/utils"
        for index in INDEX_FILES {
            let suffix = format!("{}{index}", std::path::MAIN_SEPARATOR);
            if let Some(dir) = path.strip_suffix(&suffix) {
                map.entry(dir.to_owned()).or_insert_with(|| path.clone());
            }
        }
    }
    map
}
```

### Integration

Add `extension_index: Option<&FxHashMap<String, String>>` to `ReducerContext` in `crates/graph/src/reducer/types.rs`. Build the index in `crates/cli/src/graph_builder.rs` alongside `file_set`. Pass through `run_pipeline` → `FactsPipelineBuilder::build` → `ReducerContext`.

In `ExtensionProbeReducer::resolve_specifier`: first check `extension_index.get(base_path)` — if hit, return immediately. Fall back to existing multi-probe logic on miss.

### JS extension remapping

For `./foo.js` → `.ts` remapping, also index the JS→TS mappings:
```
"src/foo.js" → "src/foo.ts"  (from JS_REMAP table)
```

This handles the common case where TypeScript projects use `.js` extensions in imports.

## Expected impact

3.5M HashSet lookups → ~700K HashMap lookups. ExtensionProbe: ~146ms → ~30ms.

## Scope

- `crates/graph/src/reducer/types.rs` — add `extension_index` to `ReducerContext`
- `crates/cli/src/graph_builder.rs` — build index, pass through
- `crates/graph/src/facts_pipeline.rs` — thread index to ReducerContext
- `crates/graph/src/reducer/builtins/extension_probe.rs` — use index when available
- `crates/resolver/src/extension_probing.rs` — add `probe_with_index` function

## Out of scope

- WorkspaceReducer speedup (different problem — bare specifier resolution)
- Changing the probing order or supported extensions
