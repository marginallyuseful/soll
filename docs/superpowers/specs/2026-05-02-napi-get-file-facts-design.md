# Design: `getFileFacts` NAPI method

**Date:** 2026-05-02
**Status:** Approved

## Problem

Callers of the soll NAPI (e.g. editor integrations, local dev tooling) need to query the
resolved import/export facts for one or more files. The key constraint is that files may
be **untracked** — not yet in the git index — so they will not be present in the existing
import graph or the git-aware blob cache.

## Goals

- Return resolved import facts (concrete root-relative paths, not raw specifiers) for any
  file that exists on disk, whether tracked or untracked.
- Default to always extracting fresh so callers never have to reason about cache staleness.
- Support an optional cache path for callers that want to trade freshness guarantees for speed.
- Surface per-file errors (file not found) without poisoning the whole batch.
- Never mutate the `Soll` instance's graph.

## Non-goals

- Writing newly-extracted facts back into the blob cache.
- Running graph-level or enrichment reducers for the queried files (specifier resolution only).
- Supporting files outside the workspace root.

## API

### Method

```ts
soll.getFileFacts(
  paths: string[],
  options?: { useCache?: boolean },  // useCache defaults to false
): FileFactsEntry[]
```

`paths` may be absolute or root-relative. The result array is parallel to the input array
(index N of the result corresponds to index N of `paths`).

### Return type

```ts
interface JsAnnotation {
  key: string    // annotation name, e.g. "barrel"
  value: Uint8Array // raw postcard-serialised bytes, opaque to callers
}

type FileFactsEntry =
  | { status: 'ok';        path: string; imports: ResolvedImport[]; exports: ExportRecord[]; annotations: JsAnnotation[] }
  | { status: 'not_found'; path: string }

interface ResolvedImport {
  specifier: string           // original import string, e.g. "./utils" or "react"
  resolvedPath: string | null // root-relative path; null when external or unresolved
  externalPackage: string | null // package name for external imports, e.g. "react"; null otherwise
  kind: 'resolved' | 'unresolved' | 'external' | 'type_only' | 'dynamic' | 'side_effect'
  isTypeOnly: boolean
}

interface ExportRecord {
  kind: 'named' | 'default' | 're_export_named' | 're_export_wildcard' | 're_export_namespace'
  names: string[]        // exported binding names
  source: string | null  // source specifier for re-exports; null for local exports
  isTypeOnly: boolean
}
```

`annotations` is a flat array of `{ key, value }` entries matching the existing `JsAnnotation`
type used throughout the NAPI (raw postcard-serialised bytes, opaque to callers).

## Resolution logic

Specifier resolution always uses the instance's existing context — `file_set`,
`extension_index`, `topology`, and `config` — which were built during the full graph build.
This means resolution accuracy matches the full pipeline for all provisions the instance was
built with (tsconfig paths, workspace packages, extension probing, etc.).

**GraphReducers and EnrichmentReducers do not run.** Barrel collapsing, browser-test overlays,
and other graph-level transforms are not applied to on-demand results. This is intentional:
those transforms require the full file set and are out of scope for a single-file query.

### `useCache: false` (default)

For each path:
1. Normalize to root-relative.
2. Stat the file — if it does not exist, return `{ status: 'not_found', path }`.
3. Read + extract facts with `extract_file_fact` (parallel across all paths via rayon).
4. For each import specifier in the extracted facts, run the SpecifierReducer chain using
   the instance's context to produce a resolved path, external package name, or unresolved
   marker.
5. Return `{ status: 'ok', path, imports, exports, annotations }`.

### `useCache: true`

For each path:
1. Normalize to root-relative.
2. Check whether the path is in `self.result.content_hashes` (was part of the last build).
3. If yes: hash the file on disk and compare.
   - **Match:** fetch `CachedFileFact` from the blob cache (for specifiers) and resolved
     edges from `self.result.graph`. Return without re-parsing.
   - **Mismatch:** fall through to fresh extraction (steps 2–5 from the default path above).
4. If the path is unknown to the graph: fall through to fresh extraction.
5. If the file does not exist at any point: return `{ status: 'not_found', path }`.

No facts are written to the blob cache regardless of the `useCache` value.

## Rust implementation sketch

### `SollInner`

```rust
pub fn get_file_facts(
    &self,
    paths: &[String],
    use_cache: bool,
    vfs: &dyn Vfs,
) -> Vec<JsFileFactsEntry>
```

- Normalizes each path to root-relative via the existing `to_root_relative` helper.
- Dispatches to the cache path or fresh-extraction path per file.
- Fresh extractions are parallelized with rayon, matching the `collect_facts` pattern.
- Specifier reducers are reconstructed from `self.config` via `compose_pipeline` (cheap:
  no I/O, just boxed trait objects). Only the `specifier_reducers` slice is used; graph and
  enrichment reducers are discarded.
- A temporary `ReducerContext` is constructed from fields already on `SollInner`:
  `topology`, `file_set`, `extension_index`, `config`, `reducer_cache`, `interner`.

### NAPI wrapper (`Soll`)

```rust
#[napi]
pub fn get_file_facts(
    &self,
    paths: Vec<String>,
    options: Option<JsGetFileFactsOptions>,
) -> napi::Result<Vec<JsFileFactsEntry>>
```

Thin wrapper that calls `self.inner.get_file_facts(...)` with `OsFs` and forwards the
result. `JsGetFileFactsOptions` is a `#[napi(object)]` struct with a single
`use_cache: Option<bool>` field (defaults to `false`).

### New JS types in `index.ts`

`FileFactsEntry`, `ResolvedImport`, and `ExportRecord` are added to `index.ts` and wired
into the `SollInstance` interface.

## Testing

- Unit tests on `SollInner::get_file_facts` using `MemoryFs` — no napi runtime needed.
- Scenarios: file in graph (cache hit), file on disk but not in graph (untracked), file not
  found, multiple paths with mixed outcomes, `useCache: true` with stale file.
- Integration test: call via the napi binding with a real repo containing an untracked file.
