# Design — Polarity-Typed Reducers: Additive by Construction, Pruning by Exception

> Approved design from the brainstorm of
> [docs/briefs/soundness-polarity-reducers.md](../../briefs/soundness-polarity-reducers.md).
> Part of the soundness-by-construction family; cross-measure review in
> [soundness-aggregate-guarantees.md](../../briefs/soundness-aggregate-guarantees.md).
> Binding interface constraints inherited from the approved
> [sealed-finalization design](2026-07-02-sealed-finalization-design.md) (SF),
> [deopt-tokens design](2026-07-02-deopt-tokens-design.md) (DT),
> [coverage-verdicts design](2026-07-05-verdict-types-design.md) (VT), and
> [top-node design](2026-07-05-top-node-design.md) (TN).

## Scope

This design bounds **who can shrink selection**. Today every reducer —
first-party or plugin — receives `&mut ImportGraph` and can silently
remove an edge; the underselection surface is unbounded and implicit.
After this measure it is: *nobody, except a sealed trait with zero
implementations and one owner-checked replacement API — plus the
inventoried annotation keys that gate downstream filtering.*

In scope:

- The **`AdditiveCtx`** context split: every existing reducer family
  loses removal power by construction.
- The sealed **`PruningReducer`** trait, shipped with **zero
  implementations**, shaped for its anticipated first consumer
  (query-time symbol-tracking prunes).
- **Owner-scoped synthetic replacement** (`replace_owned`) — the
  sanctioned form of the one real removal in the codebase
  (`BundlerReducer`).
- **Annotation polarity** (closes aggregate gap G6): prune-gating keys
  are inventoried and writable only under a capability token.
- The prune applier seam (taint-aware per TN, recording per PR-6) and
  shadow-audit wiring.

Out of scope (see Non-goals): refinement (SF decision 11 owns it),
barrel-filter extraction (TN anchored it in the BFS), resolution
*correctness*, the JS post-filtering boundary.

## Context that shaped this design

- **The removal inventory is nearly empty.** A survey of every reducer
  found exactly one removal site: `BundlerReducer` deletes chunk nodes
  *it itself minted* and re-adds them from a fresh bundler snapshot
  (`crates/graph/src/reducer/builtins/bundler.rs:117`). Everything else
  is additive. The brief's migration fear (a large pruning set to
  formalize) did not survive contact with the code.
- **The siblings already fenced the hard cases.** SF decision 11 made
  refinement a sealed atomic operation (`refine(record_id, edge)`), and
  SF-2's rust_arkitect rule already confines raw edge removal to
  `finalize/` + the refine door. TN kept barrel symbol-filtering inside
  the BFS with taint seeds structurally exempt, and reserved
  `TaintSet::is_tainted` for this design's prune applier. What remains
  for PR is the *extension-point* capability split and the annotation
  side-channel.
- **The real residual pruning power is annotations.** `BARREL` (written
  by an enrichment reducer) gates where the BFS filters; `NEXTEST_FILTER`
  and test-classification keys gate what downstream consumers run. An
  additive reducer today can shrink selection without ever touching an
  edge — and key constants can even be re-declared locally, bypassing
  any import-based fence (`rust_test_filter.rs:39` re-declares
  `rust.has_test_module` today).

## Decisions

| # | Question | Decision |
|---|----------|----------|
| 1 | What is `PruningReducer` day one? | **Sealed trait, zero implementations.** The measure's value is closure of the additive side; the trait exists so the first future pruner (symbol-tracking) lands on a reviewed, sealed, inventoried surface — the same "lands with its first consumer" pattern as SF's `refine` |
| 2 | Trait shape | **Query-time, not graph-time.** `prune(&SealedGraph, &PruneQuery)` — symbol-tracking prunes depend on the change set, so the brief's `prune(&graph)` shape is wrong; fixing it now avoids redesigning the sealed surface later |
| 3 | Context split shape | **Keep the three trait names** (`SpecifierReducer`, `GraphReducer`, `EnrichmentReducer`); change the context they receive to `AdditiveCtx`. The polarity lives in the capability surface, not the trait taxonomy — smaller public-API break, timing-envelope names unchanged |
| 4 | Refinement | **Inherited from SF decision 11 unchanged.** No third trait; `Unresolved → Resolved` upgrades go through the sealed `refine` door, which retracts the paired deopt (`ResolutionSucceeded`) atomically |
| 5 | `BundlerReducer`'s removal | **Owner-scoped synthetic replacement.** `AdditiveCtx::replace_owned` removes only nodes whose provenance matches the caller's pipeline-assigned identity — you can never remove *evidence* (extracted source structure), only your own prior assertions, while re-asserting from an authoritative snapshot |
| 6 | Annotation side-channel (G6) | **Polarity-declared keys + capability token.** Keys declared prune-gating are writable only through `PruneGateWrite`, mintable solely by sanctioned modules; the key inventory is a checked-in snapshot. Re-declaring a key locally cannot forge the token — the fence is the write API, not the constant |
| 7 | Justification representation | **Cheap data enums, no thunks.** Justifications carry ids (`symbol`, `edge`), not proofs; verification happens in the shadow lane by re-deriving from the graph. Zero allocation on the hot path because zero pruners run on the hot path today |
| 8 | Shadow-mode wiring | **CI lanes only, not user config.** `cargo xtask check-repo` and the OSS integration runs execute queries in shadow-prune mode (compute, don't apply, diff). No `soll.toml` surface — shadow is an audit tool, not a user feature |
| 9 | Barrel-filter accounting | **Cheap counters always, justifications only in shadow.** Normal runs count filtered propagations (one integer); shadow runs record per-skip `SymbolNotConsumed` justifications for the PR-7 differential. The hot loop stays allocation-free |

## The capability split

### `AdditiveCtx` — what every reducer gets

```rust
/// The only context handed to SpecifierReducer / GraphReducer /
/// EnrichmentReducer. Cannot remove or replace graph structure, by
/// construction; annotation writes are bounded by the polarity fence
/// (see Annotation polarity, incl. its stated limits).
pub struct AdditiveCtx<'a> { /* graph: &'a mut ImportGraph — private */ }

impl AdditiveCtx<'_> {
    // -- additive writes --
    pub fn add_node(&mut self, ...) -> FileId;          // provenance-stamped
    pub fn add_edge(&mut self, ...);                    // via the SF record paths
    pub fn annotate<T>(&mut self, key: AnnotationKey<T>, ...);   // non-gating keys
    pub fn annotate_gated<T>(&mut self, token: &PruneGateWrite, ...);

    // -- owner-scoped replacement (decision 5) --
    /// Removes only nodes whose provenance == self.owner (set by the
    /// pipeline, not the reducer), then adds the replacement subgraph.
    /// Runtime-checked: attempting to remove an unowned or source node
    /// is a ConservationViolation deopt → conservative → expanded: true
    /// (SF machinery; ⊤ teeth attach when TN lands), never a silent removal.
    /// Removing an owned node also removes its incident edges; if any
    /// incident edge carries FOREIGN provenance (another reducer's assertion —
    /// edges carry EdgeProvenance per SF), the operation records a
    /// ConservationViolation deopt for each foreign incident edge, never
    /// silent removal.
    pub fn replace_owned(&mut self, nodes: ..., edges: ...);

    // -- reads + facades --
    pub fn graph(&self) -> &ImportGraph;                // read-only view
    pub fn facts(&self) -> ...;  pub fn interner(&mut self) -> ...;
    pub fn deopt(&mut self, reason: DeoptReason, span: Option<Span>) -> DeoptReceipt;  // DT facade
}
```

`ReducerContext` is renamed/narrowed into `AdditiveCtx`; the `ctx.deopt`
facade DT wired in carries over unchanged, but the `pub graph: &mut ImportGraph`
field dies (replaced by read-only `graph()` and capability-gated writes).
The owner identity used by `replace_owned` and provenance stamping is
assigned by the pipeline when it constructs the ctx for each reducer —
a reducer cannot impersonate another because it never chooses its own
identity.

This is a **breaking public API change** for `soll-plugin`: every
builtin migrates mechanically (they are already additive in behavior);
third-party reducers lose removal power they should never have had. The
plugin changelog documents the migration (rename `ctx.graph.` reads to
`ctx.graph().`, adds compile errors only where a plugin was mutating).

### `PruningReducer` — sealed, empty, ready

```rust
mod sealed { pub trait Sealed {} }   // private supertrait: third-party
                                     // impls do not compile (PR-2)

pub trait PruningReducer: sealed::Sealed + std::fmt::Debug {
    fn name(&self) -> &str;
    /// Query-time: prunes may depend on the change set and reachability,
    /// not just graph shape (decision 2).
    fn prune(&self, graph: &SealedGraph, query: &PruneQuery<'_>) -> Vec<Prune>;
}

/// What a pruner may consult. Read-only by construction.
pub struct PruneQuery<'a> {
    pub change_set: &'a ChangeSet,
    pub taint: &'a TaintSet,          // TN's query API
    // symbol tables / consumption indices as the first consumer needs them
}

pub struct Prune {
    pub target: PruneTarget,
    pub justification: Justification,
}

pub enum PruneTarget {
    /// Do not propagate from `change` to `importer` in this query.
    Propagation { change: FileId, importer: FileId },
    /// Exclude this edge from this query's closure.
    Edge(EdgeId),
}

/// Cheap ids, no proofs (decision 7). The shadow sampler re-derives.
pub enum Justification {
    SymbolNotConsumed { symbol: SymbolId, edge: EdgeId },
    // extended only alongside a new PruningReducer impl (PR-8 reviews both)
}
```

### The sole applier (PR-6, TN's contract)

```rust
// crates/graph/src/pruning/apply.rs — the only code that turns a Prune
// into an actual selection change.
fn apply_prunes(prunes: Vec<Prune>, taint: &TaintSet, accounting: &mut PruneAccounting)
    -> AppliedPrunes
{
    // 1. TN rule: a prune touching a ⊤-tainted node's reachability is
    //    discarded and counted (never applied) — TaintSet::is_tainted.
    // 2. Every applied prune is recorded in accounting (report-visible).
    // 3. In shadow mode: nothing is applied; the differential is computed.
    //
    // Mechanism: apply_prunes produces a query-local exclusion set (edge ids
    // / (change,importer) pairs); the BFS consults it during traversal; the
    // sealed graph is never mutated; the set dies with the query.
}
```

Prunes are query-scoped: they filter one affected-set computation and
are never written back to the graph or cache — the sealed graph is
immutable after `finalize` (SF), and this design adds no second
mutation door.

## Annotation polarity (closes G6)

```rust
/// Declared at key-definition site. The polarity is part of the key's
/// identity, checked at write time.
pub enum KeyPolarity {
    /// Metadata: display, timing, provenance, resolution hints.
    Inert,
    /// Read by code that filters selection (BFS gating, downstream
    /// test-command construction). Writes require PruneGateWrite.
    PruneGating,
}

/// Zero-sized capability. The constructor is private to soll-core; the
/// only mint is an internal, #[doc(hidden)] function taking a WriterId.
/// A local re-declaration of the KEY cannot forge the TOKEN.
pub struct PruneGateWrite(());

/// The sanctioned-writer inventory as a closed enum — adding a writer
/// is a reviewed enum-variant diff (the rung-2 half of PR-5).
pub enum WriterId { BarrelClassifier, RustTestDetector, RustTestFilter, TestClassifier }

#[doc(hidden)]
pub fn mint_prune_gate_write(writer: WriterId) -> PruneGateWrite;
```

The fence is two-layered, and honestly characterized: **externally**
(third-party plugins) the mint is simply absent from `soll-plugin`'s
public API — rung 2/4, a plugin cannot name it. **Internally**
(first-party crates: `graph`'s barrel classifier, `facts`' test
detector) any workspace code *could* call the hidden mint, so the
internal fence is rung 6: a rust_arkitect rule pins the mint's callers
to the sanctioned writer modules, and the xtask grep backstop for
`mint_prune_gate_write` callers ships WITH this measure (not contingent
on the arkitect spike); the rust_arkitect fully-qualified-call
due-diligence spike remains named in the SF plan; if arkitect misses FQ
calls, the grep is the fence of record. The `WriterId` enum makes every
addition a reviewed diff. This is weaker than a pure type fence and is
stated as such — the alternative (per-crate sealed marker types) buys
little against a first-party author who can edit the fence anyway.

Day-one prune-gating inventory (checked-in snapshot, PR-5/PR-8 xtask):

| Key | Reader that prunes | Sanctioned writer |
|-----|-------------------|-------------------|
| `barrel` (`BARREL`) | BFS symbol filtering (where it applies) | `barrel_classifier` |
| `rust.nextest_filter` | napi/CI consumers building `-E` expressions | `rust_test_filter` |
| `rust.has_test_module` | `rust_test_filter` (transitively gates the above) | rust test detector (facts) |
| test-classification keys (`test.kind` etc.) | test-selection consumers | test classifiers |

The migration deletes today's local key re-declarations
(`rust_test_filter.rs`'s private `RUST_HAS_TEST_MODULE`) in favor of
single shared definitions — with polarity, a duplicated key definition
is not just drift risk but a fence bypass, so the xtask snapshot also
greps for duplicate key *names* across the workspace.

**Polarity declarations themselves are review-trusted.** The fence
assumes every key read by selection-filtering code is declared
`PruneGating` — a key mis-declared `Inert` bypasses it. Contained two
ways: the xtask inventory check greps annotation *reads* in the known
selection-filtering modules (`pruning/`, the BFS, the napi test-command
adapters) and fails if any read key is not in the gating inventory; and
new filtering code paths are exactly what PR-3/PR-8 reviews exist to
catch. Stated as a known limit — this is a heuristic, not a proof.

Wrong *values* under a valid token remain possible and are explicitly
someone else's territory: a wrongly-`true` `BARREL` enables symbol
filtering somewhere it shouldn't run (underselection risk — contained by
the PR-7 shadow differential, which catches filtering-vs-full
divergence, and by trusted-base row T3 review); a wrong `NEXTEST_FILTER`
misclassifies tests (OC's oracle lane). This design bounds *who*, not
*what*.

## What the BFS barrel filtering becomes

Unchanged in location and algorithm (TN's decision), formalized in
accounting:

- Normal runs: one counter — `propagations_filtered: u64` — lands in the
  report's prune accounting. Zero allocation added to the hot loop.
- Shadow runs (decision 8): the BFS records a
  `SymbolNotConsumed`-justified `Prune` per skip; the harness computes
  the unfiltered closure and asserts `full − filtered = justified` (the
  PR-7 differential). Any unexplained gap fails the lane.
- Taint seeds remain structurally exempt (TN: `BarrelUnconditional`
  entry) — the differential also asserts no tainted node's dependents
  were filtered.

## Output contract

`SoundnessReport` gains prune accounting (present from day one, mostly
zeros until the first pruner lands — the honest baseline):

```jsonc
"prunes": {
  "reducers": [],                     // name + applied/discarded counts per pruner
  "barrelPropagationsFiltered": 412,  // the BFS counter
  "discardedByTaint": 0,              // TN-rule rejections (nonzero = pruner bug surfaced)
  "replacedOwned": { "BundlerReducer": { "removed": 12, "added": 12 } }
}
```

`replace_owned` counts make a shrinking bundler snapshot visible in
every report rather than silent.

## Enforcement

| ID | Rule | Enforcement |
|----|------|-------------|
| PR-1 | `AdditiveCtx` exposes no removal/replacement API beyond owner-checked `replace_owned`; no `&mut ImportGraph` escape | Rung 2 (API surface); rung 3 trybuild: `additive_ctx_remove_edge.rs` expects E0599 |
| PR-2 | `PruningReducer` cannot be implemented outside `crates/graph/src/pruning/` | Rung 2 (sealed supertrait); rung 3 trybuild: external impl fails |
| PR-3 | Only `pruning/` names `Prune`/`Justification`/`apply_prunes` | Rung 6 (rust_arkitect import rule) |
| PR-4 | Reducer builtins and `soll-plugin` never import graph-mutation internals; `remove_node`/`remove_edge` are `pub(crate)`-confined to `finalize/`, `refine`, and `replace_owned`'s implementation | Rung 6 (rust_arkitect, extends SF-2's rule); rung 4 API snapshot |
| PR-5 | `PruneGating` keys writable only via `PruneGateWrite`; mint absent from plugin API (external fence); mint callers pinned to sanctioned modules (internal fence); key inventory + duplicate-name scan + gating-read heuristic; public-API snapshot of `soll-plugin` asserts the mint (and PruneGateWrite constructor) is absent from its public surface (current lib.rs exports only local modules; snapshot keeps it that way) | Rung 2/4 (token + API snapshot, external); rung 6 (rust_arkitect caller pin, internal); rung 8 (xtask snapshots + greps) — closes G6 |
| PR-6 | Every applied prune is recorded; `apply_prunes` is the sole applier | Rung 2 (signature: accounting is not optional); rung 7 property: applied ⊆ recorded |
| PR-7 | Shadow differential: `full closure − filtered closure = justified prunes`, and no ⊤-tainted reachability severed | Rung 7 (property + differential test); rung 8 (check-repo / OSS lanes run shadow mode) |
| PR-8 | `PruningReducer` impl inventory and `Justification` variants are a reviewed, checked-in snapshot (empty today) | Rung 8 (`xtask check-arch` snapshot diff) |
| PR-9 | `replace_owned` removes only caller-provenance nodes, and foreign-provenance incident edges trigger ConservationViolation deopts, never silent removal; violation → `ConservationViolation` deopt → conservative → expanded: true (⊤ once TN lands) | Rung 7 (property + adversarial unit test); runtime check in the one implementation |

## Testing strategy

**Compile-fail (trybuild):** removal methods absent on `AdditiveCtx`
(PR-1); external `PruningReducer` impl (PR-2); writing a `PruneGating`
key without a token (PR-5).

**Property tests** (`crates/graph`):

1. **Additive monotonicity:** for any sequence of `AdditiveCtx`
   operations (excluding `replace_owned`), the resulting affected set
   for every change set is ⊇ the pre-reducer affected set.
2. **`replace_owned` containment (PR-9):** arbitrary replacement calls
   never remove a node lacking the caller's provenance; adversarial
   attempts degrade the mode instead.
3. **Applier recording (PR-6):** applied prunes ⊆ accounting entries,
   exact counts.
4. **Taint discard (TN contract):** prunes targeting tainted
   reachability are discarded and counted, never applied.
5. **Shadow differential (PR-7):** on random graphs with barrel
   structures, `full − filtered = justified`; injecting an unjustified
   skip fails the property (mutation-style self-check).

**Fixtures:** `BundlerReducer` migration fixture (chunk refresh via
`replace_owned`, counts in report); barrel filtering counter appears in
report; duplicate-key-name detection fires on a planted duplicate.

**Contract tests:** `prunes` block shape in pipeline payloads (rides
SF-6); plugin-API migration covered by `soll-plugin`'s existing builtin
test suite compiling against `AdditiveCtx`.

## Migration steps

Each verifiable alone:

1. `AdditiveCtx` + read-only graph view; port `SpecifierReducer` /
   `GraphReducer` / `EnrichmentReducer` signatures; mechanical builtin
   migration (~all reducers, additive already); rename/narrow `ReducerContext`
   into `AdditiveCtx` (the `ctx.deopt` facade DT wired in carries over
   unchanged; the `pub graph: &mut ImportGraph` field is what dies);
   trybuild PR-1. The one compile failure — `BundlerReducer` — is
   temporarily stubbed on the old internal path.
2. Provenance stamping on `add_node` + `replace_owned` + PR-9 property;
   migrate `BundlerReducer`; remove the stub; report `replacedOwned`
   counts.
3. Annotation polarity: `KeyPolarity` on `AnnotationKey`,
   `PruneGateWrite`, migrate the four gating writers, delete local key
   re-declarations, xtask inventory snapshot + duplicate-name scan
   (PR-5).
4. `pruning/` module: sealed trait, `Prune`/`Justification`/`PruneQuery`,
   `apply_prunes` with taint discard + accounting, report `prunes` block,
   PR-2/PR-3/PR-6 checks. Zero impls registered.
5. Barrel accounting: the BFS counter (always) + shadow-mode justified
   recording + PR-7 differential property; check-repo / OSS lane wiring.
6. Enforcement closure: rust_arkitect rules (PR-3/PR-4 extending SF-2),
   `pub(crate)` confinement of `remove_node`/`remove_edge`, API snapshot,
   PR-8 empty-inventory snapshot.

**Dependencies, stated:** PR is sequenced strictly after DT completes
(DT wires ctx.deopt into ReducerContext; PR renames it); steps 4–5
additionally need TN's TaintSet and SF's SealedGraph.

## Non-goals (explicit)

- **No refinement capability.** SF decision 11 owns `Unresolved →
  Resolved`; this design adds no path that removes record-carrying
  edges.
- **No barrel-filter extraction.** TN anchored it in the BFS; this
  design formalizes its accounting only.
- **No resolution-correctness guarantees.** A `SpecifierReducer` that
  resolves to the *wrong* file corrupts evidence upstream of any
  capability fence — that is resolver-correctness territory (trusted
  base T1-adjacent), tested by resolver suites and shadow validation.
- **No JS-boundary capability.** napi consumers can post-filter affected
  sets in JavaScript; Rust capabilities stop at the FFI. Adapters echo
  the report (SF G7) so downstream filtering at least happens against
  visible soundness state. Recorded as an aggregate trusted-base
  residual.
- **No user-facing shadow mode.** Audit lanes only (decision 8).

## Known limits (explicit)

- **Wrong values under a valid token.** `PruneGateWrite` bounds who
  writes prune-gating annotations, not whether the value is right. A
  wrongly-`true` `BARREL` can underselect; the PR-7 differential and T3
  review discipline contain it; `NEXTEST_FILTER` correctness is OC's
  oracle territory.
- **Polarity declarations are review-trusted.** A prune-gating key
  mis-declared `Inert` bypasses the token fence; the gating-read grep is
  a heuristic. The declaration inventory is small and reviewed, but this
  is a convention hardened by tooling, not a type guarantee.
- **The internal mint fence is rung 6, not rung 2.** First-party code is
  pinned to sanctioned writer modules by rust_arkitect, not the
  compiler; only the plugin/FFI boundary gets the full type fence.
- **Missing additive edges are invisible here.** A reducer that fails to
  add an edge underselects, and no capability split sees an absent call
  — that class belongs to SF's conservation identities and VT's
  verdicts (and ultimately shadow validation).
- **The sealed trait is empty until symbol-tracking lands.** Until then
  PR-7's reducer-differential is vacuous (only the barrel differential
  runs); the enforcement surface is ready but unexercised — stated
  plainly so nobody mistakes "zero pruners" for "pruning is impossible."
- **`replace_owned` trusts the snapshot's authority.** A bundler plugin
  feeding a wrong (shrunken) snapshot replaces its subgraph with less;
  the report makes the shrinkage visible (`replacedOwned` counts), but
  correctness of external snapshots is a trust assumption, echoing the
  aggregate's T5 inventory.

## Interactions with sibling briefs

- **Sealed finalization (SF):** PR-4 extends SF-2's confinement rule to
  the reducer layer; `replace_owned` is implemented *inside* the fence
  as the third sanctioned door (finalize, refine, replace_owned);
  prune accounting rides the `SoundnessReport`.
- **Deopt tokens (DT):** `AdditiveCtx` carries the same `ctx.deopt`
  facade; prune discards by taint are *not* deopts (they widen nothing —
  they refuse to narrow) and live in prune accounting, keeping the two
  vocabularies distinct.
- **Top node (TN):** the applier consumes `TaintSet::is_tainted`,
  closing G1 fully (BFS half closed by TN, reducer half closed here);
  `replace_owned` violations feed `Global` taint via
  `ConservationViolation`.
- **Verdict types (VT):** no direct coupling; a future symbol-tracking
  pruner will read consumption data whose completeness is claimed by
  VT's verdicts — the trait's `PruneQuery` is where that evidence will
  surface.
- **Oracles (OC):** annotation *value* correctness for test
  classification (`NEXTEST_FILTER`, `test.kind`) is oracle-checked
  there; this design guarantees those keys have enumerable writers.
- **Aggregate:** trusted-base row T3 ("`PruningReducer` justifications")
  becomes an *empty set* on day one — the strongest possible version of
  "small, enumerable, audited"; G1 and G6 close; the claim-ladder P3
  statement ("the underselection surface is an enumerable list of
  pruning passes") becomes literally true with list length zero.
