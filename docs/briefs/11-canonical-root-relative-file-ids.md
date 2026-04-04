# Brief 11 — Canonical Root-Relative FileIds

## Problem

The interner key for `FileId` is an implementation detail that leaks across module boundaries. Depending on the code path, `FileId` values are interned with different string representations of the same file:

| Code path | Interned string | Example |
|-----------|----------------|---------|
| Fresh parse (`collection.rs:247`) | **Absolute** via `intern_path(path)` | `/workspace/src/index.ts` |
| Cache deserialisation (`cache_convert.rs:79`) | **Root-relative** via `intern(&cached.path)` | `src/index.ts` |
| Resolver (`resolver/typescript.rs`) | **Absolute** via `intern(path.to_string_lossy())` | `/workspace/src/utils.ts` |
| Extension probe (index/set) | **Absolute** via `intern(resolved_str)` | `/workspace/src/utils.ts` |
| Extension probe (VFS fallback) | **Absolute** via `intern_path(&normalized)` | `/workspace/src/utils.ts` |
| Workspace reducer | **Absolute** via `intern_path(&resolved_path)` | `/workspace/packages/foo/index.ts` |
| CLI changed-file lookup (`main.rs:320`) | **Absolute** via `interner.lookup(&path_str)` | `/workspace/src/index.ts` |

Meanwhile, `FileNode.path` (a `RootRelativePath`) is *always* root-relative. So a `FileNode` can carry a `file_id` that resolves to `/workspace/src/index.ts` while its `.path` field says `src/index.ts`. These are two representations of the same file that disagree on their canonical form.

### Consequences

1. **Cache/fresh mismatch**: A file loaded from cache gets FileId `intern("src/index.ts")`, but the resolver creates edges to FileId `intern("/workspace/src/index.ts")` — they silently disagree.
2. **Changed-file lookup failures**: The CLI looks up absolute paths, but cached files were interned with root-relative paths → `CHANGED_FILE_NOT_IN_GRAPH` false positives.
3. **No type-level enforcement**: Both paths produce a `FileId`, and a mismatch returns "not found" instead of erroring.

### Root cause

There is no single canonical constructor that enforces what string goes into a `FileId`. Raw `FileId::new(interner.intern(...))` is called ~15 places with different path formats.

## Solution

Standardise on **root-relative** as the canonical interning form for `FileId`. This matches `RootRelativePath`, which is already the canonical display/storage format everywhere else (graph nodes, cache, serialised output).

### Key changes

1. **`FileId::intern_root_relative`** — new constructor on `FileId` that takes `&RootRelativePath` and an `&mut Interner`, making the invariant explicit at the type level.

2. **`collection.rs`** — compute `RootRelativePath` *before* creating `FileId`, intern via the new constructor.

3. **`file_set` / `extension_index`** (`graph_builder.rs`) — build with root-relative path strings (strip root when populating).

4. **Pipeline `from_path`** (`pipeline.rs`) — use root-relative `PathBuf` (just `PathBuf::from(fact.path.as_str())`) instead of `fact.path.to_path(&root)`. The extension probe joins specifiers to directory — works the same with root-relative dirs if the index is also root-relative.

5. **Extension probe VFS fallback** — prepend `root` before VFS stat, then strip root from the resolved path before interning.

6. **Workspace reducer** — strip root from `resolved_path` before interning.

7. **CLI changed-file lookup** — convert absolute changed-file paths to root-relative before interner lookup.

8. **NAPI layer** — same pattern: convert to root-relative before lookup.

9. **`resolver/typescript.rs`** — not currently wired into the specifier reducer pipeline (it's used as a standalone resolver). Update to return root-relative FileIds where used.

### What stays the same

- `RootRelativePath` type — unchanged.
- `Interner` — unchanged.
- `FileId` struct — unchanged (still wraps `InternId`).
- Graph HashMap keys — still `FileId`, but now they consistently resolve to root-relative strings.
- Cache serialisation format — already root-relative, no migration needed.

### Out of scope

- Removing `InternerExt::intern_path` entirely (still useful for non-FileId interning).
- Adding runtime validation that FileId strings don't start with `/` (compile-time constructor is sufficient).

## Verification

- All existing tests pass (many already use root-relative strings in test fixtures).
- The `file_set` tests that use absolute paths need updating.
- OSS integration tests should continue to pass since the bug was latent (most runs are cache-cold).
- New unit test: `FileId::intern_root_relative` returns same id for same path.
- New integration test: cached file and resolver agree on the same `FileId` for a given file.
