# Design — The ⊤ Taint Set: Deopts With Automatic Teeth

> Approved design from the brainstorm of
> [docs/briefs/soundness-top-node.md](../../briefs/soundness-top-node.md).
> Part of the soundness-by-construction family; cross-measure review in
> [soundness-aggregate-guarantees.md](../../briefs/soundness-aggregate-guarantees.md).
> Binding interface constraints inherited from the approved
> [sealed-finalization design](2026-07-02-sealed-finalization-design.md) (SF),
> [deopt-tokens design](2026-07-02-deopt-tokens-design.md) (DT), and
> [coverage-verdicts design](2026-07-05-verdict-types-design.md) (VT).

## Revision (2026-07-05)

The mode model shipped from day one is `mode: sound | unsound` + `expanded: bool`. The `degraded` mode never existed in committed code. When a taint entry fires, it sets `expanded: true` while keeping `mode: sound` — over-selection preserves the no-miss guarantee. Identity-4 violations (if the structural weld below were bypassed) yield `ConservationViolation` → `Global` taint → `expanded: true`, not a distinct mode.

## Scope

This design defines the **consumer end** of soundness accounting: the
mechanism that makes every recorded deopt automatically conservative in
the affected-set math, so that recording a deopt *is* the expansion, with
no second decision left to forget.

In scope:

- The ⊤ model as a **taint set** derived at seal time — no synthetic
  graph nodes.
- The **scope lattice** (`Global` / `Package` / `Subtree` / `Language`)
  and the TN-4 registry of reviewed scope-narrowing arguments, with two
  subtree narrowings shipped on day one.
- BFS integration: taint entries as unconditional seeds; the structural
  guarantee that symbol-level filtering can never sever a taint path
  (TN-2, closes aggregate gap G1 for the BFS's own pruning).
- External-package changes firing ⊤ (TN-5).
- The fourth conservation identity (verdict/taint balance, TN-3).
- Explain/diagnose UX: taint aggregation and the ⊤-density metric.

Out of scope (see Non-goals): reverse-⊤, type-only propagation classes,
prune-applier machinery for future `PruningReducer`s (PR's measure — this
design ships the taint query API PR will consume).

## Context that shaped this design

- **The producer side exists.** DT records every recognized bail as a
  per-file deopt with a stable tag and mint-time location; VT derives
  per-file `Coverage` verdicts from that evidence and carries them on
  every graph node. This design consumes exactly those two artifacts —
  nothing here mints new evidence.
- **Pruning already exists inside the BFS.** `crates/graph/src/affected.rs`
  performs symbol-level filtering at query time: when propagation passes
  through a barrel, only importers that consumed a changed symbol are
  enqueued (`BFSConstraint::BarrelNamed`). TN-2 therefore cannot be
  deferred to the polarity-reducers measure — the taint-vs-pruning rule
  must bind *this* code now.
- **The sibling specs forbid synthetic nodes.** SF identity 1b ("every
  node is a discovered file") and VT-7 ("every node derives exactly one
  verdict") are load-bearing invariants. A literal ⊤ node would need a
  `FileId`, a verdict, and a carve-out in every node-iterating consumer.
  The taint-set formulation keeps ⊤ as the *model* and ships a table.

## Decisions

| # | Question | Decision |
|---|----------|----------|
| 1 | Node or taint set? | **Taint set on `SealedGraph`, consumed as BFS seeds.** Semantically identical to a ⊤ node; zero invariant pollution; TN-2 and TN-5 fall out structurally |
| 2 | Materialized or derived? | **Derived at seal time from verdicts + deopts, never persisted.** Same single-mint argument as VT decision 7: the graph cache stores evidence (deopts, origin bits), the seal derives taint; cold ≡ warm by construction |
| 3 | Scope lattice now or later? | **Full lattice designed now** (`Global` ⊒ `Package` ⊒ `Subtree`; `Language` incomparable side-branch), **two subtree narrowings shipped**: (a) non-literal dynamic import with a static relative prefix, (b) unresolved relative specifier. Everything else defaults `Global`. Every narrowing requires a written soundness argument in the TN-4 registry |
| 4 | Type-only taint | **No distinction.** A ⊤ edge from a type-only position taints like any other (brief's stated default). If measurement shows type-only taint dominates over-selection, a refinement enters through the TN-4 registry like any other narrowing |
| 5 | What maps a deopt to taint? | **`DeoptReason::taint_effect()`** — a third exhaustive method beside `tag()` and `coverage_impact()`. Adding a `DeoptReason` variant without declaring its taint consequence is a compile error. Effects: `None` (recorded, reported, no widening) or `Taints(ScopeRule)`. **Implementation structural weld:** `taint_effect()` is coded as `if self.coverage_impact() == Opacifying { Taints(Global) } else { per-variant match }`, making identity 4(b) violations (opacifying reason → no taint) unwritable in the code structure; the seal-time identity check remains as belt |
| 6 | Taint seed propagation strength | **Taint seeds enter the BFS as `BarrelUnconditional`.** A ⊤-tainted file may have changed in any way, so no symbol trace can justify filtering its dependents — even when the tainted file is itself a barrel. This is TN-2 by construction: the only pruning code path (barrel symbol filtering) is structurally bypassed for taint |
| 7 | External package changes | **Any non-empty `ChangeSet` fires `Global` taint — including purely lockfile/package changes** (TN-5). Scoped taints fire only on repo-path intersection; an external package can never be the target of a relative specifier, so not firing subtree scopes is sound |
| 8 | Mode interplay | Taint that fires is a **selection-widening deopt**: SF property 5 (`expanded` ⟺ ≥1 widening deopt) becomes non-vacuous the moment TN lands. A taint entry that exists but did not fire (scoped, no intersection) does not expand the query |

## The scope lattice

```rust
/// Where a ⊤ taint can reach. Ordering is set inclusion of the file
/// universe each scope denotes; Global is the lattice top.
pub enum TopScope {
    /// "Could be anything" — the universe. The only scope that external
    /// (non-path) changes intersect.
    Global,
    /// Anything inside one workspace package (denoted by its root dir).
    Package(RootRelativePath),
    /// Anything under one directory subtree.
    Subtree(RootRelativePath),
    /// Any file of one language. Incomparable with Package/Subtree;
    /// below Global. No shipped narrowing uses it, and — deliberately —
    /// no firing semantics are defined here: whether external package
    /// changes of a language's ecosystem intersect it is exactly the
    /// kind of question its future registry argument must answer.
    Language(Language),
}
```

A scoped taint **fires** for a query when the change set intersects the
scope: `Subtree(d)`/`Package(d)` fire iff some changed *path* (including
deletions) is under `d`; `Global` fires for every non-empty change set —
including change sets that are only external packages (decision 7).

Soundness direction: mapping a deopt to any scope *other than* `Global`
is a claim ("the unknowable target cannot live outside this scope") and
requires a written argument (TN-4). Mapping to `Global` is always sound.

### Shipped narrowings (day one)

Both target the same syntactic fact: **a relative specifier resolves
against its importer's directory**, so its target is confined to the
resolved subtree.

| # | Deopt class | Scope | Argument sketch (full text in registry doc) |
|---|-------------|-------|--------------------------------------------|
| N1 | `dynamic-import-non-literal` with a static relative prefix (`import(\`./locales/${x}\`)`) | `Subtree(resolve(importer_dir, "./locales"))` | The template's static prefix pins the directory; the dynamic tail selects within it. If the prefix climbs outside the repo root or contains no static directory, fall back to `Global` |
| N2 | `unresolved-specifier` where the specifier is relative | `Subtree(resolve(importer_dir, prefix))` | A relative specifier cannot name an external package or an absolute path; its resolution target is confined to the resolved directory. Same root-escape fallback |

Everything else — `Opaque` coverage, non-relative dynamic imports,
`macro-generated-code`, `unhandled-opaque-construct`,
`internal-accounting-loss`, unresolved bare specifiers — maps to
`Global`.

### The TN-4 registry

One module, `crates/soundness/src/taint/registry.rs`, is the exhaustive
narrowing table. Each entry carries a link to its written argument:

```rust
/// A reviewed scope-narrowing. An entry without a committed argument
/// document fails CI (rung 8).
pub struct ScopeNarrowing {
    pub deopt_tag: &'static str,
    /// Computes the scope from the full `DeoptReason` payload (e.g. the
    /// specifier's static prefix) + the origin file's directory. Falls
    /// back to Global whenever the payload doesn't support the narrowing.
    pub scope_rule: ScopeRule,
    pub argument: &'static str,         // "docs/soundness/scoped-tops/relative-dynamic-import.md"
}
```

`cargo xtask check-arch` verifies: every registry entry's `argument` path
exists and is non-empty; every `taint_effect()` returning a non-`Global`
scope routes through a registry entry; and the registry matches a
checked-in snapshot, so *any* change — new narrowing, scope change, or
widening back to `Global` — produces a reviewable snapshot diff.
(Widening is always sound and needs no argument doc; it still shows up
in the diff.)

## Derivation — taint from evidence

```rust
/// Derived by the seal, never persisted, never mutated after sealing.
pub struct TaintSet {
    /// Fire on any non-empty change set.
    global: Vec<TaintEntry>,
    /// Fire on scope intersection.
    scoped: Vec<(TopScope, TaintEntry)>,
}

pub struct TaintEntry {
    pub file: FileId,                 // the ⊤-importer
    pub evidence: DeoptEntry,         // tag + mint-time location (VT's projection)
}
```

The seal (`PipelineFinalizer::finalize`, SF's read side) walks every
file's recorded deopts once — taint derives **solely from deopts**;
coverage is not a second input (an `Opaque` verdict is itself derived
from an opacifying deopt per VT, so consulting both would double-count):

```
for (file, deopts) in per-file deopt map (fact-phase + graph-phase):
    for deopt in deopts:                       // full DeoptReason, typed payload
        match deopt.reason.taint_effect():
            None            → (reported only)
            Taints(rule)    → taint.push(rule.scope(&deopt.reason, file), entry(file, deopt))
```

Derivation reads the **full `DeoptReason`** — scope rules need the typed
payload (N1's template prefix, N2's specifier), which `DeoptEntry`'s
tag+location projection deliberately drops. This works cold and warm
because **DT's `CachedFileFact` schema and SF's `GraphCacheFile` schema
persist the full `DeoptReason` including typed payloads** (resolution A1,
committed in those specs' revisions). Warm-path scope derivation reads
them directly; the cold ≡ warm property test remains the regression net.

Watch mode needs no new machinery: `apply_batch` re-seals, the taint set
re-derives, and SF's retraction exactness (a re-analyzed file whose
deopt disappeared drops its entries) carries over — the
watch-equivalence property extends to taint.

### Identity 4 — verdict/taint balance (TN-3)

The fourth conservation identity, checked at seal alongside SF's three:

> (a) Every recorded deopt whose `taint_effect()` is `Taints(_)` has
> exactly one corresponding `TaintEntry`, and the taint set contains
> nothing else. (b) Every node whose coverage class is `Opaque` has at
> least one `Global` taint entry — the weld to VT: an opacifying reason
> accidentally mapped to `TaintEffect::None` cannot slip through.

Because derivation is the only constructor and runs in the same seal,
the identity is checked by recomputing counts from the inputs and
comparing — the same "guarantee by construction, verify anyway" pattern
SF uses for node coverage (1b). A mismatch is a `ConservationViolation`
→ `Global` taint → `expanded: true` (the airbag direction: soll bugs
over-select, never under-select).

## BFS integration

`SealedGraph::affected(seeds, filters)` gains one step between SF's seed
classification and the BFS:

```
1. classify seeds (SF identity 2)                        — unchanged
2. if change set non-empty:
       enqueue every taint.global entry
       enqueue every taint.scoped entry whose scope intersects the seeds
3. taint-enqueued files enter as BFSConstraint::BarrelUnconditional
4. BFS proceeds                                          — unchanged
```

- **TN-1** (affected ⊇ ⊤-importers ∪ dependents): step 2 makes every
  fired taint entry a seed; BFS closure does the rest. Property-tested
  over random graphs (see Testing).
- **TN-2** (no prune severs a taint path): the only pruning in the
  system is barrel symbol filtering inside this BFS, and step 3
  structurally exempts taint seeds from it — `BarrelUnconditional` is
  the existing "propagate regardless of symbols" constraint. There is no
  taint-awareness *check* because there is no code path that could
  filter a taint seed. When PR lands `PruningReducer`s, its prune
  applier consumes `TaintSet::is_tainted(file)` — the query API this
  design exports — and G1 closes fully.
- **TN-5**: `compute_with_deps` feeds changed external packages into the
  `ChangeSet`; decision 7 makes them fire `Global` taint. A repo whose
  only change is a lockfile bump selects every ⊤-importer and its
  dependents — the trpc/undici shadow-validation miss class, now
  structurally covered.
- Deleted paths participate in scope intersection (they are changed
  paths in the `ChangeSet`), so a deletion under `src/locales/` fires
  `Subtree(src/locales)` taints.

Empty change set → no firing, `affected(∅) = ∅` — unchanged.

**Viral propagation through re-export chains:** The exemption for taint
seeds propagates virally because `barrel_forward_symbols` (in
`affected.rs`) treats any forward dependency reached with
`BarrelUnconditional` as a wildcard (lines ~137-147): if a barrel's
forward target was enqueued with `BarrelUnconditional`, the function
returns `None` (unconditional propagation), causing the barrel itself to
propagate unconditionally even if the barrel was reached with
`FromNonBarrel`. This means a barrel re-exporting from a tainted file
(whether that file is itself a barrel or not) will propagate to all its
importers, not just those consuming symbols from the tainted portion. The
check at line ~143 (`if matches!(target_constraint,
BFSConstraint::BarrelUnconditional)`) and the resulting wildcard return
(~147) implement this viral mechanism. The final enqueue of such barrels'
importers is at lines ~221-223.

## Output contract

- **`SoundnessReport`** gains the taint block with the density metric
  (brief question 4):

  ```jsonc
  "taint": {
    "entries": 17,                 // taint entries in the sealed graph
    "fired": 14,                   // entries that widened THIS query
    "pinnedFiles": 14,             // distinct files selected via taint
    "graphShare": 0.011,           // pinnedFiles / total nodes — the ⊤-density metric
    "byTag": {                     // aggregation, not per-file noise
      "dynamic-import-non-literal": { "constructs": 3, "pinned": 9 },
      "unresolved-specifier":       { "constructs": 2, "pinned": 5 }
    }
  }
  ```

- **`affected --explain`**: taint-selected files carry an attributed
  chain, aggregated by construct so messy repos read as inventory, not
  mystery:

  ```jsonc
  { "file": "src/app.ts", "via": "taint",
    "cause": { "tag": "dynamic-import-non-literal",
               "origin": "src/loader.ts", "line": 42, "column": 10,
               "scope": "subtree:src/locales" } }
  ```

- **`soll diagnose`**: the remediation loop — constructs sorted by
  pinned-file count: *"3 constructs pin 14 files (1.1% of graph) into
  every affected set; fix `import(x)` at src/loader.ts:42 to restore
  pruning for 9 of them."*

- **Identities**: the report's `identities` block (SF) gains the fourth
  entry (`verdictTaintBalance: Held | Violated(n)`).

## Enforcement

| ID | Rule | Enforcement |
|----|------|-------------|
| TN-1 | For any non-empty change set, affected ⊇ fired-taint files ∪ their transitive dependents | Rung 7 property test over random graphs + random taint sets |
| TN-2 | No prune severs a path from a ⊤-tainted node to a dependent: taint seeds are structurally exempt from barrel symbol filtering; future pruners must consult `TaintSet::is_tainted` | By construction (taint seeds enter as `BarrelUnconditional`; the only filtering code path exempts them) + rung 7 reachability-preservation property — closes G1 for the BFS; full closure rides PR |
| TN-3 | Every `Opaque` verdict and every `Taints(_)` deopt yields exactly one taint entry (identity 4) | Rung 2 (`taint_effect()` exhaustive match — unclassified variant is a compile error; structural weld: opacifying coverage → `Global` taint coded directly in the implementation); rung 7 (seal-time balance identity + property test); violation → `Global` taint + `expanded: true` |
| TN-4 | Non-`Global` scope mappings require a registered, reviewed, committed soundness argument | Rung 8 (xtask: registry ↔ argument-doc existence check; append-only snapshot; unregistered narrowing fails CI) |
| TN-5 | Changed external packages fire `Global` taint | Rung 7 (unit + property tests on the `compute_with_deps` path) |

## Testing strategy

**Property tests** (`crates/graph`):

1. **TN-1 closure:** random DAG + random taint entries + random non-empty
   change set → every fired entry's file and all its transitive
   dependents are in the affected set.
2. **Taint-through-barrels:** a ⊤-tainted barrel's importers are all
   selected even when symbol filtering would have excluded them
   (constructed adversarially: importer consumes a symbol that did not
   change).
3. **Scope monotonicity:** widening any entry's scope never shrinks the
   affected set; `Global` ⊒ any scope (lattice order respected by
   firing).
4. **Identity-4 balance:** for arbitrary verdict/deopt configurations,
   entry counts reconcile; mutated (dropped-entry) taint sets are caught.
5. **Cold ≡ warm ≡ watch:** taint derives identically from a cold build,
   a warm cache load, and any `apply_batch` partition (extends SF
   properties 1–2).
6. **Empty change set:** no firing, no widening, mode unaffected.

**Fixtures** (`crates/graph`, `crates/integration-tests`):

- `import(someVar)` in `loader.ts`; change an unrelated file → `loader.ts`
  and its dependents affected; report shows `fired`, explain attributes
  the construct (the founding "teeth" fixture).
- `import(\`./locales/${x}\`)` → change inside `src/locales/` fires the
  subtree taint; change *outside* it does not (N1's precision), but a
  `Global`-tainted control file still fires (contrast pair).
- Relative unresolved specifier whose `../..` prefix escapes the repo
  root → falls back to `Global` (N2's fallback).
- Lockfile-only change set → ⊤-importers selected (TN-5, the shadow-miss
  regression).
- Deletion under a scoped subtree fires the scoped taint.

**Contract tests:** `taint` block shape in every pipeline-command
payload; explain `via: taint` entries; identity-4 entry in `identities`;
FFI adapters echo the taint summary (rides SF-6/G7 suites).

**Shadow-harness measurement (the honesty number):** the shadow
validation lane runs selection with taint firing enabled and disabled,
reporting the per-repo pruning delta — the empirical cost of ⊤ that the
brief demands before any further scope narrowing is argued.

## Migration steps

Each verifiable alone:

1. `crates/soundness`: `TopScope`, `ScopeRule` (payload-consuming),
   `TaintEffect`, `DeoptReason::taint_effect()` (exhaustive), registry
   module with N1/N2 entries + argument docs under
   `docs/soundness/scoped-tops/` (TN-3 compile half, TN-4 artifacts).
2. `crates/graph/src/finalize/`: `TaintSet` + `TaintEntry`, seal-time
   derivation from coverage + retained deopts, identity 4 + report
   plumbing (TN-3 runtime half).
3. BFS seeding: the firing step in `SealedGraph::affected`,
   `BarrelUnconditional` entry for taint seeds, TN-1/TN-2 properties +
   the founding teeth fixture.
4. Externals: `ChangeSet` package changes fire `Global` (TN-5) + the
   lockfile regression fixture.
5. Output: report `taint` block + identity-4 entry, explain attribution,
   `soll diagnose` construct ranking, contract tests, FFI echo.
6. Enforcement closure: xtask registry/argument-doc check + append-only
   snapshot (TN-4); shadow-harness with/without-⊤ measurement lane.

**Dependencies, stated:** steps 1–2 need VT's `Coverage`/`DeoptEntry` and
SF's `finalize/` + retained deopt map; step 4 needs SF's `ChangeSet`;
step 5 rides SF's report surfaces. Nothing waits on PR or OC — PR will
consume `TaintSet::is_tainted` when it lands.

## Non-goals (explicit)

- **No reverse-⊤.** "Something unknown imports F" (codegen, external
  consumers) is not modeled. Recorded as aggregate trusted-base row T5
  inventory; a future measure may design it.
- **No type-only propagation classes** (decision 4). The evidence spans
  exist; a future narrowing argument may use them.
- **No synthetic graph nodes.** ⊤ is a model; the datum is the taint
  set.
- **No taint persistence.** Derived at every seal (decision 2).
- **No prune-applier framework.** That is PR's measure; this design
  exports the query API it will consume.
- **No test-runner semantics.** Which *tests* run from an affected set
  is OC's territory; taint stops at file selection.

## Known limits (explicit)

- **⊤ is only as good as deopt production.** A construct class nobody
  detects produces no deopt and no taint. The producer side (DT
  obligations, VT verdicts) owns that gap; this design is purely the
  consumer.
- **Pruning collapse on messy repos is by design.** Many tainted files →
  selection approaches "run everything" — honest, but it tanks the
  headline pruning number exactly where the pitch targets. The
  with/without-⊤ shadow measurement quantifies it per repo; the N1/N2
  narrowings and future registry entries are the recovery lever.
- **Scope narrowings are trusted-base additions.** Every registry entry
  is a human-reviewed soundness argument (aggregate row T9 discipline:
  reviewed like production code). The registry keeps them enumerable;
  the append-only snapshot keeps changes visible.
- **Global taint on external changes is coarse.** A lockfile bump
  selects every ⊤-importer even if the bumped package is provably
  unrelated. Narrowing that (package-scoped taint from import specifier
  analysis) is a future registry argument, not day-one machinery.

## Interactions with sibling briefs

- **Verdict types (VT):** taint consumes `CoverageClass` (`Opaque` →
  `Global`) and `DeoptEntry` evidence; VT's "sketch, not binding" taint
  rule is hereby made binding, with one refinement: `Partial` files
  taint per-deopt via `taint_effect()`, not wholesale — a `Partial` file
  whose only deopt is non-taint-mapped is *not* pinned. `Inert` never
  taints, which is what keeps ⊤ from swallowing every asset file.
- **Deopt tokens (DT):** `taint_effect()` joins `tag()`/`coverage_impact()`
  as the third exhaustive obligation on `DeoptReason`;
  `internal-accounting-loss` (the airbag) maps `Global`, completing DT
  decision 3's "→ ⊤ → `expanded: true`" promise.
- **Sealed finalization (SF):** identity 4 joins the seal; the report,
  mode derivation (property 5 becomes non-vacuous), retraction, and
  watch equivalence all extend without interface changes.
- **Polarity reducers (PR):** the sharpest cross-measure rule
  (justifications must be taint-aware) becomes a one-line contract:
  the prune applier consults `TaintSet::is_tainted` before applying any
  prune touching a tainted node's reachability.
- **Oracles (OC):** none directly; taint density feeds the same report
  OC's waiver stamps will live in.
- **Aggregate:** claim ladder P2 lands with this measure ("recorded
  deopts select conservatively"); G1 closes for the BFS now and fully
  with PR; the ⊤-density measurement plan (G8) is migration step 6.
