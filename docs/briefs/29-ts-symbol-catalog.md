# Feature Brief 29 — Sound TypeScript Symbol Catalog & Symbol-Level Test Selection

## Problem

Soll's affected-set computation is file-level: any change to a file marks every
transitive importer affected. `SymbolFlow` already annotates edges with the
names that flow through them, but nothing tracks *which symbols changed* or
*which declarations reference them*, so the flow data cannot prune anything.
Concretely:

```
// utils.ts exports `formatDate` and `parseDate`
// a.test.ts imports { formatDate }, b.test.ts imports { parseDate }
// Developer edits only `parseDate`
// Today: both test files selected. Goal: only b.test.ts — and within it,
// only the test() blocks whose reference set reaches parseDate.
```

Two additional forces shape this feature:

1. **Soundness must be a construction property.** The soundness-by-construction
   briefs (verdicts, deopt tokens, ⊤ teeth) diagnose today's failure mode:
   silence is the path of least resistance, and collectors already ignore their
   `_diagnostics` parameter. Symbol-level pruning is the most dangerous pruning
   soll will ever do — it must be impossible to prune without a machine-checked
   justification, and impossible to bail without a recorded, selection-expanding
   deopt.
2. **The catalog is a product surface, not an implementation detail.** The
   MCP server (brief 30) serves symbol lookup, traces, and details directly
   from this catalog. It must be persisted, queryable, and carry spans.

## Scope

### In scope

- **Soundness core in `soll-core`**: `Coverage` verdict lattice, `Deopt`
  drop-bomb token with closed `DeoptReason` taxonomy, concurrent
  `SoundnessLedger`, `SoundnessReport` output.
- **Symbol catalog types in `soll-core`**: declarations, references,
  test blocks, per-declaration hashes, per-file coverage verdict.
- **TS/TSX extraction in `soll-parser`**: top-level declarations with spans
  and export status; body-level references attributed to their enclosing
  declaration; `test()`/`it()`/`describe()` blocks as first-class entries.
- **Facts integration**: catalog carried on `FileFact`, per-declaration
  content hashing for changed-symbol detection.
- **Store persistence**: catalog serialized alongside `CachedFileFact`;
  cache schema version bump (verdicts are relative to the extractor version).
- **Symbol graph in `soll-graph`**: declaration-to-declaration edges built by
  joining `SymbolFlow` edge data with catalog references, through re-export
  chains.
- **Symbol-level affected**: changed-declaration seeds propagated over the
  symbol graph, with file-level fallback wherever coverage is not `Complete`.
- **Test-case selection**: affected `test()` blocks reported with names and
  spans, enabling per-test filters (`jest -t`, vitest `-t`); whole-file
  fallback whenever a test block's reference attribution deopts.
- **CLI**: `soll affected --granularity symbol` and `soll symbols` query
  command; `SoundnessReport` embedded in JSON output.
- **Property tests** for the soundness invariants (see below).

### Out of scope

- Rust/Kotlin/PHP symbol catalogs (file-level behavior unchanged; Rust is a
  follow-up brief).
- CommonJS (`require`) — ESM only, matching existing parser scope.
- Adapter changes beyond consuming the smaller selection (jest/vitest adapter
  plumbing for `-t` filters ships with the catalog but runner-specific escaping
  quirks are handled in the adapters' existing test-selection code paths).
- The full soundness-family rollout to *existing* collectors (⊤ node
  retrofits, sealed finalization of the whole pipeline). This brief lands the
  core types and uses them for the symbol path; retrofitting old collectors is
  incremental follow-up work.
- Snapshot files (jest `.snap`): there is no static import edge to a snapshot,
  so snapshot-only changes are not modeled by the symbol graph. Known gap,
  documented; adapters keep whatever snapshot heuristics they have today.
- Fixing the pre-existing file-level gap for **non-literal dynamic imports**:
  `import(expr)` with a non-literal specifier has *no file-level edge today*
  (the existing collectors only capture literals). The catalog records the
  deopt and makes the gap visible in the report, but closing it is a separate
  parser/collector fix.
- MCP server (brief 30, separate plan that consumes this catalog).

## Design

### Layer 0 — Soundness core (`soll-core`)

Three new modules, lifted from the soundness briefs, scoped to what the symbol
path needs but designed for pipeline-wide adoption:

**`coverage.rs`** — closed-world verdict, no `Default` impl:

```rust
pub enum Coverage {
    Complete,                    // "every declaration and reference extracted"
    Partial(Vec<DeoptReason>),   // non-empty; specific constructs bailed
    Opaque(DeoptReason),         // treat file as anything-goes
}
```

Merge is a lattice meet (`Complete > Partial > Opaque`; merging `Partial`s
unions reasons). Scoped as a *syntactic* claim.

**`deopt.rs`** — `#[must_use]` drop-bomb token. Constructing a `Deopt` and not
discharging it into the ledger is a `debug_assert` failure (release: auto-record
+ log, fail-open to over-selection). `DeoptReason` is a closed enum:
`NonLiteralDynamicImport`, `NamespaceReexportAmbiguity`, `ComputedMemberAccess`,
`EvalLikeConstruct`, `UnresolvedSpecifier`, `ParseDesync`, `DynamicTestName`,
`TestBlockIndirection`, `MutableExportBinding`, `TestFrameworkMock`,
`ReexportCycle`, `StaleCacheVerdict`.

**`ledger.rs`** — `SoundnessLedger` (sharded per rayon worker, merged at the
single graph sync point). `record(Deopt)` is the only discharge path.
`finalize()` seals it into a `SoundnessReport`: per-file verdicts, every deopt
with reason + span, and the *effect* each deopt had (which fallback edge or
whole-file selection it forced). The report rides the CLI JSON output.

### Layer 1 — Catalog types (`soll-core::catalog`)

```rust
pub struct SymbolDecl {
    pub id: SymbolId,           // interned qualified name, e.g. "OrderService.create"
    pub kind: DeclKind,         // Function | Class | Method | Getter | Setter | Const | Let
                                // | TypeAlias | Interface | Enum | Namespace | TestBlock | SuiteBlock
    pub span: Span,             // full declaration span (byte range)
    pub name_span: Span,        // identifier span for display
    pub exported: ExportStatus, // No | Named | Default
    pub decl_hash: DeclHash,    // xxHash of the declaration's source slice
}

pub struct SymbolRef {
    pub from: SymbolId,         // enclosing declaration (attribution)
    pub to: RefTarget,          // Local(SymbolId) | Imported { specifier, imported: SymbolId }
    pub span: Span,
}

pub struct FileCatalog {
    pub decls: Vec<SymbolDecl>,
    pub refs: Vec<SymbolRef>,
    pub module_level_refs: Vec<RefTarget>, // top-level statements: affect the whole module
    pub coverage: Coverage,
}
```

Design decisions:

- **Test blocks are declarations.** A `test("adds", cb)` call becomes a
  `SymbolDecl { kind: TestBlock, id: intern("test:adds") }` whose callback-body
  references are attributed to it. `describe` blocks nest via qualified names
  (`"suite:checkout/test:adds"`). Dynamic test names (template literals,
  variables) → `Deopt(DynamicTestName)` → the file's test selection falls back
  to whole-file.
- **Module-level code is ⊤ within the file.** References made by top-level
  statements (side effects, mutable module state) affect *every* declaration in
  the file: if a changed symbol reaches `module_level_refs`, the whole file is
  treated as changed. This is the conservative answer to shared module state.
- **Attribution is syntactic.** A reference inside a nested closure attributes
  to the outermost enclosing declaration. Anything without a clear enclosing
  declaration attributes to module level (conservative).
- **Class field initializers attribute to the class declaration**, and an
  affected class declaration affects all of its member declarations
  (containment propagation). Getters and setters of the same name are distinct
  `DeclKind::Getter`/`DeclKind::Setter` declarations — no ID collision.
- **Type-only imports propagate as value refs.** `import type` cannot be
  pruned in v1: const enums inline values into consumers, and type changes
  flip test outcomes under type-checking runners (ts-jest compile errors).
  Over-selective for erased-type-only cases; sound. Precision refinement is
  follow-up work.
- **Test lifecycle hooks propagate to the whole suite.** References inside
  `beforeEach`/`beforeAll`/`afterEach`/`afterAll` callbacks attribute to every
  test block in the enclosing suite (file-level hooks: every test block in the
  file).
- **Module mocks deopt the file.** Any `jest.mock`/`jest.doMock`/`vi.mock`
  call (they hoist and change module semantics) records
  `Deopt(TestFrameworkMock)` → whole-file test selection for that file.
- **`decl_hash` is span-slice hashing.** Whitespace-only movement above a
  declaration changes its span but not its slice, so hashes are stable under
  unrelated edits. Formatting changes inside a declaration do change the hash —
  over-selection, never under-selection.

### Layer 2 — Extraction (`soll-parser::ts_catalog`)

New tree-sitter pass over the existing TS/TSX parse tree (same parse, second
walk — no second parse). Emits `FileCatalog`. The extractor's cardinal rule:
**every AST construct is either handled or produces a `Deopt`** — the walk
exhaustively matches node kinds, and the fallthrough arm constructs a token.
`Coverage` for the file is derived from the collected deopt set, so the
extractor cannot claim `Complete` while having bailed.

Known deopt-producing constructs (v1): `export =`, ambient `declare global`,
computed member access on imported namespaces, `eval`/`new Function`,
re-assigned exported `let` bindings, dynamic `import()` with non-literal
specifiers (already tracked file-level).

### Layer 3 — Facts + store

`FileFact` gains `catalog: FileCatalog`. Changed-symbol detection compares old
vs new catalog for a changed file: a declaration is *changed* if its
`decl_hash` differs, is new, or was removed; if either catalog side is not
`Complete`, all declarations count as changed (`Deopt(StaleCacheVerdict)` if
served from an incompatible cache). `CachedFileFact` schema version bumps; the
cache key fingerprints the extractor version so stale `Complete` claims can
never be served.

### Layer 4 — Symbol graph + affected (`soll-graph`)

A `SymbolGraphReducer` (enrichment stage) joins three existing data sources:
edge `SymbolFlow` (which names cross the file edge), resolver output (which
file an import lands in, through re-export chains — already enumerated per
concept.md), and the catalogs (which declaration exports the name, which
declarations reference it). Product: declaration-level edges
`(file_a, decl_x) -> (file_b, decl_y)`. Re-export chain walks carry a visited
set; revisiting a file records `Deopt(ReexportCycle)` and emits a conservative
top edge instead of looping.

Affected propagation (symbol granularity):

1. Seeds: changed declarations from Layer 3; changed files without `Complete`
   coverage seed *all* their declarations **and** their file node (pure
   file-level behavior).
2. BFS over symbol edges; crossing into a file via a wildcard or file-level
   `SymbolFlow` expands to all declarations of the importer (existing
   `SymbolFlow::file_level()` semantics become the ⊤ edge).
3. A file is affected iff any of its declarations is affected or it is
   file-level affected. **Invariant: symbol-affected files ⊆ file-affected
   files**, checked by property test and (debug builds) asserted at finalize.
4. Test selection: affected `TestBlock` declarations → per-test filters;
   any deopt touching a test file → whole-file selection for it.

### Layer 5 — CLI surface

- `soll affected --granularity symbol [--base <ref> | --changed <files>]` —
  output extends the existing JSON contract with `affectedSymbols`,
  `affectedTests` (file + test name path + span), and `soundness`
  (the `SoundnessReport`).
- `soll symbols <file>` — dump the file's catalog (decls, refs, coverage).
- Default granularity remains `file`; symbol granularity is opt-in until
  shadow validation (existing plan) has run against it.

## Soundness invariants (property-tested)

| # | Invariant |
|---|-----------|
| 1 | **Subset**: symbol-granularity affected files ⊆ file-granularity affected files, for all change sets |
| 2 | **Self-inclusion**: every changed file is in its own affected set |
| 3 | **Deopt monotonicity**: adding a deopt never shrinks the affected set |
| 4 | **Verdict honesty**: a file with any recorded deopt cannot be `Complete` (enforced by construction; tested anyway) |
| 5 | **Ledger conservation**: every constructed `Deopt` is discharged (drop-bomb) and every discharged deopt appears in the `SoundnessReport` |
| 6 | **Fallback equivalence**: with all files `Opaque`, symbol granularity produces exactly the file-granularity result |

## Tradeoffs

- **Second AST walk per file.** Catalog extraction roughly doubles per-file
  parse-stage work for TS. Acceptable: extraction is batch-parallel, and the
  walk shares the existing tree. Budget check in the perf harness before merge.
- **Cache size.** Catalogs (decls + refs) are the largest facts soll stores.
  Postcard + zstd, interned IDs throughout; measure on a 5k-file repo.
- **Conservative module-level semantics** will disappoint on files with heavy
  top-level side effects — they get no intra-file pruning. Correctness first;
  the deopt report tells users exactly why.
- **`decl_hash` includes comments/formatting** inside a declaration. Cheap,
  sound, slightly over-selects on comment-only edits. Not worth a
  token-stream hash in v1.

## Test scenarios (spec anchors for the plan)

1. Named-import pruning: change one of two exports → only the importing test
   file of that export selected.
2. Test-block granularity: two `test()` blocks referencing different imports →
   only the reaching block selected.
3. Re-export chain: change origin decl behind `export * from` → consumers of
   that name selected through the chain.
4. Wildcard import (`import * as ns`) with static member access → member-level
   pruning; with computed access → deopt, whole file.
5. Module-level reference: changed symbol referenced at top level → all
   declarations of that file affected.
6. Dynamic test name → `DynamicTestName` deopt → whole-file test selection,
   deopt visible in report.
7. Parse desync / `Opaque` file → identical result to file-level granularity.
8. Cache round-trip: catalog + verdict survive store; extractor version bump
   invalidates `Complete` claims.
