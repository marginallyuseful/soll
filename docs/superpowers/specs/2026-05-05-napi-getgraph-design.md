# NAPI `Soll.getGraph(extras?)` — Design

**Status:** Approved (brainstorming complete, awaiting plan)
**Date:** 2026-05-05
**Branch base:** `feat/connect-raw-import-specifier-with-resolved-value`
**Supersedes:** `feat/get-graph-napi` (unmerged; same idea, narrower shape)

## Goal

Expose the soll import graph to JavaScript via the napi binding as a single, idiomatic, per-file JSON payload. JS consumers should be able to do everything `soll inspect` shows them — and more — without stitching internal data structures together.

## Why

Current napi surface forces consumers to assemble a graph picture from
several thin getters (`getFiles`, `getAffectedFiles`, no edge or symbol
introspection at all). The `feat/get-graph-napi` branch took a first
pass but (a) re-runs the resolver per call instead of reading the
already-built graph, (b) doesn't expose the recently-added
`FileEdge.rawSpecifier`, `EdgeKind`, or `SymbolFlow`, and (c) returns
raw postcard bytes for annotations.

This spec replaces that branch with a graph-walking implementation that
exposes everything in one call.

## Non-goals

- Replacing or refactoring `getAffectedFiles` / `getFileFacts`.
- Exposing the in-memory graph directly via NAPI references (we
  serialise to plain JS values).
- External package dependency edges (`external_deps_rev`) or full
  external sub-graph metadata — out of scope for v1.
- Cycle reporting (already available separately).
- `rawSpecifier` for external imports — set to `null` in v1; can be
  added in a follow-up by extending the external-imported-by index.

---

## API contract

### Method signature (TypeScript)

```ts
interface SollInstance {
  // … existing methods …

  /**
   * Returns the full import graph as an array of per-file entries,
   * sorted by path.
   *
   * `extras` is an optional list of file paths (absolute or
   * root-relative) to force-include. Each is checked on disk:
   *   - missing files are silently dropped
   *   - files already in the graph are no-ops
   *   - new files trigger an internal rebuild that mutates the live
   *     graph; subsequent getAffectedFiles / getGraph calls also see
   *     them
   */
  getGraph(extras?: string[]): FileEntry[]
}
```

### Per-file payload

```ts
type GetGraphResult = FileEntry[]      // sorted ascending by `path`

type FileEntry = {
  path: string                         // root-relative, e.g. "src/utils.ts"
  annotations: Record<string, JsonValue>   // decoded via TypeTag dispatch
  exports: ExportRecord[]
  imports: ImportEdge[]                // outgoing file→file edges
  externalImports: ExternalImport[]    // outgoing file→package edges
}

type ExportRecord = {
  kind:
    | "named"
    | "default"
    | "reExportNamed"
    | "reExportWildcard"
    | "reExportNamespace"
  names: string[]                      // local exported names; empty for wildcard re-exports
  source: string | null                // raw specifier for re-exports; null for local
  isTypeOnly: boolean
}

type ImportEdge = {
  to: string                           // root-relative target path
  rawSpecifier: string | null          // null for synthetic edges (not in source)
  kind:
    | "resolved"
    | "unresolved"
    | "typeOnly"
    | "dynamic"
    | "sideEffect"
  isTypeOnly: boolean                  // mirrors FileEdge.is_type_only
  symbols: SymbolFlowJs
}

type SymbolFlowJs =
  | { wildcard: true }
  | { wildcard: false; names: string[] }   // empty names = file-level
  | null                                    // no symbol info recorded

type ExternalImport = {
  package: string                      // e.g. "react", "@trpc/server"
  rawSpecifier: string | null          // always null in v1
}
```

### Sort order

- `FileEntry[]` ascending by `path`.
- Within each file: `imports` sorted by `(to, rawSpecifier)`,
  `externalImports` sorted by `(package, rawSpecifier)`. Stable across
  calls.

### Annotation decoding

Annotation values use the same `TypeTag`-dispatched deserialiser
that `soll inspect` uses today (`extract_annotations` →
`deserialize_by_tag`). Unknown tags or failed deserialisation are
silently skipped — matching `soll inspect` and ensuring forward
compatibility when new annotation types are added.

### Synthetic edges

Edges added by reducers (test→vitest config, css→vite config, tsconfig
extends, plugin-authored edges) appear in `imports` with
`rawSpecifier === null`. This is the marker — consumers that want
"only real source-text imports" can `.filter(e => e.rawSpecifier !==
null)`.

### Behaviour reference table

| Call | Effect |
|------|--------|
| `getGraph()` | Returns current graph; no rebuild. |
| `getGraph([])` | Same as `getGraph()`. |
| `getGraph(['src/x.ts'])` where `x.ts` is in the graph | No-op; returns. |
| `getGraph(['src/x.ts'])` where `x.ts` is on disk but not in graph | Rebuilds and adds to live graph; returns updated graph. |
| `getGraph(['src/missing.ts'])` where file doesn't exist | Silently dropped; no diagnostic, no error. |

---

## Architecture

### Data sourcing

Walk the live `ImportGraph` after the build. The graph already holds
every resolved/synthetic edge with `kind`, `rawSpecifier`,
`symbolFlow`, plus the `external_imported_by` reverse index for
external packages, plus annotated `FileNode`s. `getGraph` is a
serialisation pass — O(N + E), no resolver work.

### Approaches considered (and rejected)

- **Re-run the resolver per import** (the existing
  `feat/get-graph-napi` branch's approach). Walks `ParsedFile.imports`
  and re-resolves each specifier. ~24× slower in the existing
  benchmark, can't surface synthetic edges (not in `parsed_files`),
  can't surface `symbolFlow` (computed during graph build, not during
  resolution). **Rejected.**
- **Hybrid (walk for edges, resolver for unresolved diagnostics).**
  Adds complexity for marginal gain; build-time diagnostics already
  cover unresolved cases. **Rejected.**

### Where the code lives

1. **Annotation extractor relocation.** Move
   `extract_annotations` (+ `deserialize_by_tag`) from
   `crates/cli_inspect/src/annotate.rs` into `soll-core` next to
   `Annotations` and `TypeTag`. `cli_inspect` re-exports / depends on
   it; `napi` depends on it directly. Most natural home — same module
   that owns the type system.

2. **JS-facing types.** Add `JsFileEntry`, `JsImportEdge`,
   `JsExternalImport`, `JsExportRecord`, and the tagged-union
   `JsSymbolFlow` to `crates/napi/src/conversions.rs`. Reuse
   `JsExportRecord`/`JsResolvedImport` from the unmerged
   `feat/get-graph-napi` branch where shapes match — port shape, do
   not port the implementation. The tagged-union `symbols` field
   needs a `kind` discriminant + optional `names` because
   `napi_derive::napi(object)` doesn't directly support serde-untagged
   enums.

3. **Conversion logic.** New file `crates/napi/src/get_graph.rs`. One
   pass over `graph.nodes()`; per node, walk `graph.imports(id)` for
   file→file edges and the `external_imported_by` index inverted into
   per-file lists. Annotation decoding via the relocated
   `extract_annotations`. Exports collected from the parser facts
   (implementation strategy TBD by planner; warm-cache builds may
   need to populate via empty rebuild, persist exports on `FileNode`,
   or read from the blob cache).

### Rust signatures

```rust
impl SollInner {
    pub fn get_graph(
        &mut self,
        extras: Option<Vec<String>>,
        vfs: &dyn Vfs,
    ) -> Vec<JsFileEntry>;
}

#[napi]
impl Soll {
    #[napi]
    pub fn get_graph(
        &mut self,
        extras: Option<Vec<String>>,
    ) -> napi::Result<Vec<JsFileEntry>>;
}
```

### Path normalisation

`extras` accept absolute or root-relative paths via
`WorkspacePath::from_input`. Result paths are always root-relative.

---

## Testing

### Unit tests — `crates/napi/tests/get_graph_tests.rs`

Tests use `SollInner` directly with `MemoryFs`, no napi runtime:

1. Empty graph → `[]`.
2. Single file, no imports.
3. Resolved file→file edge: `kind === "resolved"`, `to` matches,
   `rawSpecifier` matches source.
4. Unresolved edge: `kind === "unresolved"`, `rawSpecifier`
   preserved.
5. Type-only import: `kind === "typeOnly"`, `isTypeOnly: true`.
6. Dynamic import: `kind === "dynamic"`.
7. Side-effect import: `kind === "sideEffect"`.
8. External import: appears in `externalImports`; `rawSpecifier` is
   `null`.
9. Re-export wildcard: export shape correct, edge present in
   `imports`.
10. Synthetic edge (e.g. tsconfig extends or vitest config):
    `rawSpecifier === null`.
11. Symbol flow named: `symbols: { wildcard: false, names: [...] }`.
12. Symbol flow wildcard: `symbols: { wildcard: true }`.
13. Annotation decoding: set a `BarrelInfo`; verify it round-trips as
    a JSON object.
14. Sort order: entries by `path`; `imports` by `(to, rawSpecifier)`.
15. `extras` already in graph: no rebuild, returned graph unchanged.
16. `extras` new file: rebuild fires, file appears in result and in
    subsequent `getAffectedFiles`.
17. `extras` missing file: silently dropped.
18. Idempotence: two consecutive `getGraph()` calls produce identical
    output.
19. Path normalisation: absolute and root-relative `extras` both
    work; result paths always root-relative.

### Integration test

One test through the napi-built `Soll` class with a small workspace.
Build, call `getGraph`, snapshot the JSON. Catches conversion /
camelCase / serde issues that pure-Rust unit tests miss.

### Cross-cutting tests

- Port the existing `cli_inspect/src/annotate.rs` round-trip tests to
  the new `soll-core` location.
- One `cli_inspect` integration test confirming behaviour did not
  regress after the move.

---

## Performance notes

- O(N + E + sum of annotations). No resolver invocations.
- Sorting is O(N log N) for files plus O(E_f log E_f) per file's edge
  lists — negligible compared to the build itself.
- Annotation decoding is the dominant per-node cost. The
  `deserialize_by_tag` dispatch is cheap; postcard decoding for
  large annotations (e.g. a `VitestConfig`) dominates per-call cost.
- Expected payload size on a 1358-file workspace: somewhat larger than
  the existing branch's 1.47 MB because we add edge data and decoded
  annotations, but the difference is bounded — no `importedBy`
  duplication, no per-edge schema overhead.

---

## Open questions deferred to planning

These are implementation choices, not API design choices, and belong
to the planning phase:

1. **Where do `exports` live on warm-cache builds?** If
   `parsed_files` is empty after a graph-cache hit, `getGraph` either
   needs to (a) trigger an empty rebuild (matches existing branch),
   (b) persist exports on `FileNode`, or (c) read from the blob
   cache. Pick during planning.
2. **napi-rs serialisation of the tagged `symbols` union.** Confirm
   the exact shape `napi_derive::napi(object)` produces for the
   `kind`-discriminated form, or pick an alternative encoding that
   serialises cleanly across the FFI boundary.
3. **Sort key for synthetic edges** with `rawSpecifier === null` —
   group them last? Sort by `to` only? Pick during planning.

---

## Out of scope / follow-ups

- `rawSpecifier` for external imports (requires extending
  `external_imported_by` to carry per-edge data).
- Exposing the external→external dependency sub-graph
  (`external_deps_rev`).
- A `getGraph` overload that returns only a subset (e.g. just the
  reachable closure of a seed file). `soll inspect` already covers
  this from the CLI side.
- Cycle reporting in the `getGraph` payload — already available
  separately.
