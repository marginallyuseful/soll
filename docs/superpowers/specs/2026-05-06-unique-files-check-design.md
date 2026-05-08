# Unique Files Check — Design

**Status:** Approved (brainstorming complete, awaiting plan)
**Date:** 2026-05-06
**Branch context:** follows `feat/napi-get-graph`

## Summary

Add a strict filename-uniqueness check that reuses soll's existing source-file
discovery. Exposed as a single new method on the NAPI `Soll` class:

```ts
soll.findDuplicateFiles(): DuplicateGroup[]
```

Two source files collide when their lowercase basename stems (filename minus
final extension) are equal. The engine reports every collision; there is no
allowlist and no path-based exclusion. The caller decides how to react.

## Goals

- Make filename uniqueness a hard, machine-checkable property of the codebase.
- Reuse the post-build `Soll` instance — no new file traversal, no graph
  reconstruction.
- Keep the engine pure and total: no errors, no I/O, O(N) over the discovered
  file list.

## Non-goals

- No CLI subcommand in this spec. The CLI surface can be added later as a thin
  wrapper around the same engine.
- No allowlist, ignore-list, or stem-exception mechanism. The check is strict
  by design; callers filter the result if they need to.
- No content-hash-based duplicate detection. Only basename stems are compared.
- No detection across non-source files (YAML, JSON, MDX, fixtures, etc.) — the
  check operates exclusively on soll's discovered source-file set.

## Detection rule

The collision key for a file is:

```
lowercase(Path::file_stem(path))
```

Two files collide iff their keys are equal. Concretely:

| Path | `file_stem()` | Key |
|---|---|---|
| `src/Button.tsx` | `Button` | `button` |
| `lib/button.ts` | `button` | `button` *(collides)* |
| `src/utils/format.ts` | `format` | `format` |
| `src/helpers/format.ts` | `format` | `format` *(collides)* |
| `Button.test.tsx` | `Button.test` | `button.test` *(does not collide with `button`)* |
| `types.d.ts` | `types.d` | `types.d` |
| `Makefile` | `Makefile` | `makefile` |
| `.eslintrc` | `.eslintrc` | `.eslintrc` |
| `.eslintrc.js` | `.eslintrc` | `.eslintrc` *(collides with `.eslintrc`)* |
| path with no filename component | `None` | *skipped* |

Notes:

- `Path::file_stem()` strips only the final extension. `Button.test.tsx`
  therefore has stem `Button.test`, not `Button`. Tests and a same-named
  module coexist by design.
- `to_lowercase()` is the Rust stdlib `String::to_lowercase`, which is
  Unicode-correct. Source filenames are nearly always ASCII; Unicode behavior
  matters only for unusual cases.
- Files for which `file_stem()` returns `None` are silently skipped. Source
  files cannot hit this in practice.

## API surface

### TypeScript (consumer-facing)

Added to `crates/napi/src/index.ts`:

```ts
/** A group of files that share the same lowercase basename stem. */
export interface DuplicateGroup {
  /** The lowercase stem (filename minus final extension) all paths share. */
  stem: string;
  /** Git-root-relative paths sharing this stem. Sorted ascending. ≥2 entries. */
  paths: string[];
}

export class Soll {
  // ... existing members

  /**
   * Find files whose basename stems collide.
   *
   * Stem rule: lowercase of the filename with the final extension stripped.
   * Strict — every collision is reported. No allowlist, no path-based
   * filtering. Empty array means every discovered file has a unique stem.
   *
   * Groups are sorted by stem; paths within a group are sorted ascending.
   *
   * Must be called after `build()`. Reuses the discovered source-file list;
   * does not re-traverse the filesystem.
   */
  findDuplicateFiles(): DuplicateGroup[];
}
```

### Rust engine

New module `crates/discovery/src/duplicates.rs`:

```rust
use soll_core::path::RootRelativePath;

pub struct DuplicateGroup {
    pub stem: String,
    pub paths: Vec<RootRelativePath>,
}

/// Group input paths by `lowercase(file_stem())` and return groups with ≥2 entries.
///
/// Sort: groups by stem ascending; paths within a group ascending.
/// Empty input or all-unique stems → empty Vec.
pub fn find_duplicate_files(files: &[RootRelativePath]) -> Vec<DuplicateGroup>;
```

Total function. No `Result`, no I/O, no panics for any input.

### NAPI wrapper

Method added to the existing `#[napi] impl Soll { ... }` block in
`crates/napi/src/graph_api.rs` — same location as `getGraph` and
`getAffectedFiles`, since all three operate on the post-build file list.

```rust
#[napi]
impl Soll {
    // ... existing methods

    #[napi]
    pub fn find_duplicate_files(&self) -> napi::Result<Vec<JsDuplicateGroup>> {
        let inner = self.inner.read();
        let paths = inner.discovered_paths()?;
        Ok(soll_discovery::duplicates::find_duplicate_files(paths)
            .into_iter()
            .map(JsDuplicateGroup::from)
            .collect())
    }
}
```

This requires a small accessor on `SollInner` (also in `graph_api.rs`):

```rust
impl SollInner {
    /// Returns the discovered source-file paths captured during `build()`.
    /// Errors if `build()` has not been called.
    pub fn discovered_paths(&self) -> Result<&[RootRelativePath], BuildError>;
}
```

If `SollInner` already retains the snapshot post-build, the accessor is a
one-liner exposing existing state. If it does not, the implementation will
need to store the path list alongside the build result. This is verified
during implementation; no design change either way.

`JsDuplicateGroup` lives in `crates/napi/src/conversions.rs` next to the
other `Js*` types (`JsFileEntry`, `JsAffectedFile`, etc.). Conversion from
`DuplicateGroup` is a straightforward `From` impl that turns each
`RootRelativePath` into a `String`.

## Algorithm

1. Allocate `HashMap<String, Vec<RootRelativePath>>`.
2. For each input path, compute `lowercase(file_stem())`. Skip on `None`.
   Push the path into the bucket for that key.
3. Drain the map. Keep buckets with `len >= 2`. Sort each bucket's paths
   ascending. Collect into `Vec<DuplicateGroup>`. Sort groups by `stem`.

Cost: O(N) hashmap operations + O(K log K) sort over K duplicate groups.
No file I/O. Microseconds for typical repo sizes.

## Error model

The engine has no error path. `find_duplicate_files` is a total function over
its input.

The NAPI method returns `napi::Result` only because `discovered_paths()`
errors when `build()` hasn't run. Successful path: never errors, never panics.

No diagnostics envelope. The result is the bare `Vec<DuplicateGroup>` /
`DuplicateGroup[]` — empty means clean.

## Testing

Three layers, matching how `getGraph` is tested.

**Engine unit tests** (`crates/discovery/src/duplicates.rs`,
`#[cfg(test)] mod tests`):

- Empty input → empty `Vec`.
- All unique stems → empty `Vec`.
- Two files, same stem → one group, two paths sorted ascending.
- Case-insensitivity: `Button.tsx` + `button.ts` → one group, stem `button`.
- Extension-insensitivity: `format.ts` + `format.tsx` → one group, stem `format`.
- Three-way collision → one group, three paths.
- Multiple independent groups → groups sorted by stem.
- Non-colliding multi-extension: `Button.tsx` and `Button.test.tsx` →
  empty `Vec`.
- Multi-extension collision: two `types.d.ts` in different dirs →
  one group, stem `types.d`.

**NAPI Rust-side test** (in the existing `graph_api.rs` test module that
already covers `getGraph`):

- Build a small fixture, assert `inner.find_duplicate_files()` returns the
  expected groups.
- One clean case, one with-duplicates case.
- Exercises the post-build accessor + engine integration without the napi
  runtime.

**End-to-end NAPI integration test**
(`crates/napi/tests/find_duplicate_files_napi_integration_tests.rs`,
mirroring `crates/napi/tests/get_graph_napi_integration_tests.rs` introduced
by `b236fa64 test(napi): end-to-end snapshot test for getGraph JSON shape`):

- Fixture with known collisions, call `find_duplicate_files` through the
  napi-exported API, assert/snapshot the JSON-equivalent shape.
- Locks the wire shape: field names, sort order, empty-result case.

**Verification:** `cargo xtask verify --filter duplicates` during
development; `cargo xtask verify` before commit.

## File-by-file change list

- `crates/discovery/src/duplicates.rs` — **new**: engine + unit tests.
- `crates/discovery/src/lib.rs` — `pub mod duplicates;` + re-export of
  `find_duplicate_files` and `DuplicateGroup`.
- `crates/napi/src/conversions.rs` — add `JsDuplicateGroup` and its `From<DuplicateGroup>` impl.
- `crates/napi/src/graph_api.rs` — add `find_duplicate_files` napi method on
  `Soll` and `discovered_paths` accessor on `SollInner` (introduce the
  accessor only if it doesn't already exist).
- `crates/napi/src/index.ts` — add `DuplicateGroup` interface and
  `findDuplicateFiles` declaration on `Soll`.
- `crates/napi/tests/find_duplicate_files_napi_integration_tests.rs` — **new**: end-to-end integration test.

No CLI changes. No config changes. No new crates. No changes to discovery
internals beyond the new module.

## Open questions

None. Design is approved.

## Decisions log

| Decision | Outcome |
|---|---|
| What counts as a duplicate? | Lowercase basename minus final extension. Case-insensitive, extension-agnostic. |
| Allowlist or strict? | Strict. No allowlist. Caller filters if needed. |
| Scope of files? | Only soll's discovered source files. Reuses `SourceSnapshot`. |
| Surface? | NAPI only, post-build. CLI deferred to a future change. |
| Return shape? | `DuplicateGroup[]` — `{ stem, paths }`. Empty array means unique. No envelope. |
| Engine placement? | `crates/discovery/src/duplicates.rs` (pure function on the discovered file list). |
| NAPI placement? | Method on `Soll` in `crates/napi/src/graph_api.rs` alongside `getGraph` / `getAffectedFiles`. |
