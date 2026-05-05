# Feature Brief — Carry Raw Import Specifier on `FileEdge`

## Problem

The graph records that `src/index.tsx` imports `src/utils.tsx` as a `from → to`
edge, but it drops the *reason* for that connection on the floor. Specifically,
the raw import specifier text written by the developer (`./utils.tsx`,
`@/utils`, `react`, …) is consumed by the resolver chain in
`crates/graph/src/reducer/pipeline.rs::resolve_specifier_loop` and never
recorded on the resulting `FileEdge`.

Consumers that want to answer “*which* import in `from` produced the edge
to `to`?” currently have to re-parse the source file or join facts back onto
the graph by `(from, to)` — a brittle join when one source file imports the
same target through multiple statements (e.g. an `import` plus a re-export).

This is the separable enhancement explicitly punted by the
[`tsconfig-paths` unshadowing fix](../../bugfix.md):

> *Out of scope: Exposing post-reducer graph edges to JS consumers. The fixed
> pipeline makes `getFileFacts` already correct for the resolver use case; a
> graph-edges API is a separable enhancement and should get its own brief if/when
> needed.*

## Desired outcome

1. Every `FileEdge` produced by an import statement (or re-export) carries the
   raw specifier text the developer wrote — interned, not allocated per edge.
2. Synthetic edges (test-file → config, vitest workspace → project,
   tsconfig `extends`, css chunks → vite config, plugin-authored edges, …)
   leave the new field as `None`. The data model is *honest*: edges without
   an originating import statement do not get a fabricated specifier.
3. The CLI (`soll inspect`) edge surface exposes the raw specifier in
   `camelCase` JSON (`rawSpecifier?: string`) on every edge that has one.
4. The napi `getFileFacts` per-file `ResolvedImport` shape already carries
   `specifier` (raw); a regression test pins this so the original use case
   from the `tsconfig-paths` bugfix stays correct.
5. No regression in affected-set BFS or `cargo xtask verify` numbers — hot
   traversals do not read the new field.

Acceptance check:

```bash
cargo xtask verify
# all green, including a new test that asserts an edge produced from
# `import x from "./utils"` carries `raw_specifier == Some("./utils")`.
```

## Design

### Storage shape

Add one direct field to `FileEdge` (mirroring the existing pattern; do **not**
introduce a generic key/value bag — see *Why not a `meta` bag* below).

```rust
// crates/graph/src/types.rs
pub struct FileEdge {
    pub from: FileId,
    pub to: FileId,
    pub kind: EdgeKind,
    pub is_type_only: bool,
    pub symbol_flow: Option<SymbolFlow>,
    pub raw_specifier: Option<ModuleSpecifier>,  // NEW — None for synthetic edges
}
```

`ModuleSpecifier` is the existing interned wrapper used on
`ParsedImport.specifier` (`crates/facts`). Cost: one `Option<u32>`-shaped
field on the edge (≤ 8 bytes), zero per-edge allocation. Resolution to
`&str` happens only at JSON-render time, via the same interner the graph
already carries.

### Construction

The single import-statement edge-build site is in
`crates/graph/src/reducer/pipeline.rs::resolve_specifier_loop` (around lines
352–424). The loop variables already include the interned specifier id
(`spec_id`) and the resolved `String` (`specifier`). Keep the interned
`ModuleSpecifier` in scope through the loop and pass it into the two
`FileEdge { … }` literals (the `Resolved`/`Dynamic` branch and the
`Unresolved/Skip` placeholder branch).

Every other `FileEdge { … }` literal — in `reducer/builtins/{bun_config,
vitest_config, jest_config, playwright_config, vite_config, css_pipeline,
bundler, browser_test, tsconfig_dep}.rs`, plus `crates/napi/src/graph_api.rs`
(`addEdge`) — passes `raw_specifier: None`. These edges are synthesized
from configuration relationships, not parsed imports, and have no specifier
to record.

### Cache round-trip

Add an optional field to `CachedGraphEdge` in `crates/store/src/types.rs`:

```rust
pub struct CachedGraphEdge {
    // ... existing fields
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_specifier: Option<String>,
}
```

`#[serde(default)]` makes existing on-disk caches load as
`raw_specifier: None`, no version bump required. The
`graph_to_cached` / `graph_from_cached` round-trip in
`crates/graph/src/graph_cache.rs` resolves the interned `ModuleSpecifier`
to `String` on serialize and re-interns on deserialize, mirroring how
`symbols` are handled today.

### CLI / JSON surface

Add a field to `InspectEdge` in `crates/cli_inspect/src/output.rs`:

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InspectEdge {
    pub from: String,
    pub to: String,
    pub kind: String,
    pub is_type_only: bool,
    pub symbols: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_specifier: Option<String>,  // NEW
}
```

The `traverse` → `lib.rs` projection currently passes a tuple
`(_from_id, from_path, to_path, kind_str, is_type_only, symbols)` from
`CollectedEdge` into `InspectEdge`. Extend the tuple with the resolved
specifier string and thread it through.

### Napi surface

`crates/napi/src/graph_api.rs::addEdge` (line ~440) constructs `FileEdge { …,
raw_specifier: None }` — its callers are JS plugins authoring synthetic
edges, which by definition have no source-text specifier. The signature does
not change in this PR.

The `getFileFacts` shape (`ResolvedImport.specifier: string`, declared in
`crates/napi/dist/index.d.ts`) already carries the raw specifier per import.
That field stays as-is — renaming it for parity with `InspectEdge` would be
a breaking JS-API change for no win. We add a regression test that pins the
existing behaviour for the original tsconfig-paths use case from the
preceding bugfix.

The asymmetry is intentional: `ResolvedImport` is a per-file fact view
keyed on the import statement; `InspectEdge` is a per-edge graph view
keyed on `(from, to)`. Different surfaces, different field names.

### Why not a `meta` bag

There is a recent, codebase-specific reason to prefer a direct field over a
generic key/value bag for edge metadata. From `crates/graph/src/types.rs`,
on the `symbol_flow` field:

> *This replaces the generic `Annotations` bag previously used to store
> `SymbolFlow` under `SYMBOL_FLOW_KEY`. By storing `SymbolFlow` directly,
> we avoid three allocations per edge: the `Vec` for the annotations list,
> the `String` key, and the postcard serialization buffer.*

So the team has already tried bag-style metadata on edges, measured the cost,
and migrated *off* of it onto direct fields — specifically because edges are
10–100× more numerous than nodes and per-edge allocations show up in graph
build profiles. Re-introducing a bag for `raw_specifier` alone would repeat
that mistake.

The bag pattern can earn its keep later if **3+ sparse per-edge fields**
accumulate (e.g. `line`, plugin-attribution, comment text). At that point the
tradeoff flips and an `Option<EdgeAnnotations>` bag becomes the right choice.
That is a future call, not a today call (YAGNI).

### Order of changes inside the PR

1. `crates/facts` — confirm `ParsedImport.specifier` is already an interned
   `ModuleSpecifier`; no change needed there.
2. `crates/graph/src/types.rs` — add `raw_specifier: Option<ModuleSpecifier>`
   to `FileEdge`.
3. `crates/graph/src/reducer/pipeline.rs` — populate from the loop variable.
4. `crates/graph/src/reducer/builtins/*` — add `raw_specifier: None` to each
   `FileEdge { … }` literal.
5. `crates/store/src/types.rs` + `crates/graph/src/graph_cache.rs` —
   round-trip the optional string.
6. `crates/cli_inspect/src/{output,lib,traverse}.rs` — extend the projection.
7. `crates/napi/src/graph_api.rs` — `None` for `addEdge`’s synthesized
   edges. `getFileFacts`’s existing `specifier` field is unchanged; add a
   regression test pinning it for the tsconfig-paths fixture.

## Out of scope

- **Line / column on the edge.** Punted explicitly. Adding `line: Option<u32>`
  is a small parser-side touch (compute byte-offset → line at parse time on
  `ParsedImport`, copy across at edge construction) but it is a separable
  change. Re-open in a follow-up brief if a consumer asks for it.
- **A generic `meta` / annotations bag on `FileEdge`.** Out of scope for this
  PR; revisit only when ≥3 sparse per-edge fields exist (see *Why not a `meta`
  bag* above).
- **Synthetic edge attribution.** Synthetic edges keep
  `raw_specifier: None`. If we later want to label them
  (`vitest-config-link`, `tsconfig-extends`, …) that becomes a separate
  enum/field, not a fake specifier string.
- **Changing the `EdgeKind` enum.** The existing kinds (`Resolved`,
  `Unresolved`, `TypeOnly`, `Dynamic`, `SideEffect`) plus `is_type_only`
  already cover the “type of import” question.
- **Extending napi `addEdge` to accept a `rawSpecifier` argument.** Plugins
  that author edges from JS today are synthesizing structural edges, not
  imports; they have no specifier to record. If a future plugin needs to
  attach one, expose it then.

## Risk

- **Edge-arena memory.** Adds one `Option<u32>`-shaped field per edge
  (≤ 8 bytes). Negligible at typical project sizes.
- **Cache forward-compat.** `#[serde(default)]` on `CachedGraphEdge` covers
  loading old caches; new caches written by this build are still readable by
  any consumer that ignores unknown fields. No invalidation key bump needed.
- **JSON shape change for `InspectEdge`.** The new field is
  `skip_serializing_if = "Option::is_none"`, so synthetic edges keep their
  current minimal shape. Existing consumers that don’t look for the field are
  unaffected; consumers that *do* parse the JSON with strict typing should be
  audited (the napi `getFileFacts` typings and any downstream TS clients).
- **Affected-set / BFS performance.** Hot graph traversals don’t read
  `raw_specifier`. No expected change in `cargo xtask verify --post-plan`
  numbers; verify before merging.

## Test plan

New tests, in priority order:

1. **Unit (graph):** an import-statement edge built through
   `compose_pipeline` carries `raw_specifier == Some("./utils")` for a
   relative import and `Some("@/utils")` for a tsconfig-paths-aliased import.
2. **Unit (graph):** a synthetic edge built by one of the config reducers
   (e.g. `vitest_config.rs` workspace-to-project) has
   `raw_specifier == None`.
3. **Unit (cache):** round-tripping an `ImportGraph` through
   `graph_to_cached` / `graph_from_cached` preserves `raw_specifier` on
   import edges and `None` on synthetic edges.
4. **Backward-compat (cache):** loading a cache file that was written before
   this change (no `raw_specifier` field) deserializes successfully with
   every edge’s `raw_specifier == None`.
5. **Integration (CLI):** `soll inspect <file>` JSON output contains
   `rawSpecifier` on import edges and omits it on synthetic edges.
6. **Regression (napi):** `getFileFacts` continues to return `specifier`
   alongside `resolvedPath` on each `ResolvedImport`, pinning the original
   use case from the `tsconfig-paths` brief. (No code change — guard against
   future regression.)
7. **Regression:** existing affected-set and oracle tests pass unchanged.

## Estimate

Small. ~80–150 LOC of production change (one new field, ~13 trivial
construction-site updates, four serialization touch points) plus tests.
One focused PR.
