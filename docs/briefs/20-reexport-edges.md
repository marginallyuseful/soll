# Brief: Re-export edges, barrel detection, and symbol-aware affected propagation

## Problem Statement

`filescope inspect <file>` does not show import edges for re-export statements:

```ts
// libs/jwt/src/index.ts
export { JwtVerifier } from './jwt-verifier';
export { JwtSigner } from './jwt-signer';
export * from './types';
```

The `imports` array is empty even though these re-exports create data dependencies. If `jwt-verifier.ts` changes, `index.ts` is affected — but the graph has no edge.

Beyond fixing edges, **barrel files** (files that only re-export) deserve special treatment in affected analysis. When a file behind a barrel changes, only consumers that import the specific changed symbol through the barrel should be marked affected — not all consumers of the barrel. Star exports (`export *`) break this symbol-level tracing and should emit diagnostics.

## Root Cause

The reducer pipeline (`crates/graph/src/reducer/pipeline.rs`, lines 96–116) builds edges exclusively from `fact.parsed.imports`. Re-exports are parsed correctly into `fact.parsed.exports` as `ExportKind::ReExportNamed`, `ReExportWildcard`, and `ReExportNamespace` — each carrying a `source: ModuleSpecifier` — but are **never fed into the specifier resolution loop**.

## Design

### 1. Re-export edge creation (pipeline fix)

In the pipeline's specifier-resolution phase, after collecting work items from `fact.parsed.imports`, also collect work items from `fact.parsed.exports` for any `ExportKind` variant that carries a `source` specifier (`ReExportNamed`, `ReExportWildcard`, `ReExportNamespace`).

- `is_type_only` from the `ExportRecord` is forwarded so `export type { Foo } from './bar'` produces a `TypeOnly` edge.
- For `ReExportNamed`: symbols are the `local` names from `ExportedName` (the symbol imported from the source).
- For `ReExportWildcard`: symbols is empty (all symbols re-exported, none named).
- For `ReExportNamespace` (`export * as Foo from '...'`): symbols contains the namespace name.

### 2. Barrel file detection (enrichment reducer)

A file is a **barrel** when it contains only re-exports (and optionally local type exports) with no substantive code. Detection heuristic:

- Every export is a re-export (`ReExportNamed`, `ReExportWildcard`, `ReExportNamespace`)
- No import records exist that are not covered by a re-export source (i.e. no side-effect imports to non-re-exported modules)
- No local `Named`/`Default` exports with implementations

Add `is_barrel: bool` to `FileNode`. A new `BarrelClassifierReducer` (enrichment reducer, like `TestClassifierReducer`) sets this flag.

Surface `isBarrel` in the `InspectData` JSON output.

### 3. Star-export diagnostic

When a barrel file contains `export * from '...'`, emit a diagnostic:

- `ErrorCode::StarExportInBarrel` (new variant)
- Message: `"star export in barrel file prevents symbol-level affected analysis"`
- File: the barrel file path
- Help: `"replace with named re-exports: export { Foo, Bar } from './types'"`

This diagnostic is emitted during the barrel classification enrichment phase.

### 4. Symbol-aware affected propagation through barrels

When the affected-set BFS reaches a barrel file, instead of marking all of the barrel's importers as affected, check which symbols from the changed file flow through the barrel:

1. The changed file `C` is behind barrel `B` via re-export edge `B → C` with symbols `[Foo, Bar]`.
2. For each consumer `D` that imports from `B`, check `D`'s import edge symbols against the re-exported symbols from `C`.
3. If `D` imports `Foo` from `B` and `Foo` traces to `C`, mark `D` as affected.
4. If `D` imports `Baz` from `B` and `Baz` traces to a different source, skip `D`.
5. If the barrel has any `ReExportWildcard` edges, **fall back to the current behaviour** (mark all importers as affected) — we cannot determine symbol provenance.

This change is scoped to `AffectedSet::compute` and only activates for nodes where `is_barrel == true`.

### 5. Nested barrel chain propagation

Barrel files can chain: `index.ts → sub/index.ts → impl.ts` where both index files are barrels. When `impl.ts` changes, the symbol must propagate through `sub/index.ts` (barrel) and then through `index.ts` (barrel) to reach consumers.

The BFS in `AffectedSet::compute` already handles this naturally because it processes the reverse graph iteratively. When `impl.ts` is the seed:
1. BFS reaches `sub/index.ts` (barrel) — filters importers by symbol overlap
2. `index.ts` is enqueued (because it re-exports the relevant symbol from `sub/index.ts`)
3. BFS reaches `index.ts` (barrel) — filters ITS importers by symbol overlap with the edge from `index.ts → sub/index.ts`

The key requirement: when a barrel is enqueued as affected, the BFS must track **which symbols** caused it to be affected, so it can filter the next level. This requires augmenting the BFS state from `HashSet<FileId>` to `HashMap<FileId, HashSet<SymbolId>>` — each visited node carries the set of "affected symbols" that propagated to it.

For non-barrel nodes, affected_symbols is "all" (represented as `None` = unconditional propagation). For barrel nodes, affected_symbols is the specific set from the edge that triggered the enqueue.

Star exports at any level in the chain collapse to unconditional propagation from that point onward.

## Scope

- **In scope**: pipeline re-export edges, barrel detection, star-export diagnostic, symbol-aware propagation (including nested barrel chains), tests for all
- **Out of scope**: barrel collapsing/inlining optimization, napi binding changes
