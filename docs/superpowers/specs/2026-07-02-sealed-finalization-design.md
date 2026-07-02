# Design — Sealed Finalization & Conservation Identities

> Approved design from the brainstorm of
> [docs/briefs/soundness-sealed-finalization.md](../../briefs/soundness-sealed-finalization.md).
> Part of the soundness-by-construction family; cross-measure review in
> [docs/briefs/soundness-aggregate-guarantees.md](../../briefs/soundness-aggregate-guarantees.md).

## Scope

**Isolated measure, siblings as given interfaces.** This spec designs the
sealed pipeline boundary and its conservation identities. It treats the
following as external interfaces defined by sibling briefs, specifying only
what the finalizer needs from them:

- `Deopt` / `SoundnessLedger` / `DeoptReason` — [soundness-deopt-tokens.md](../../briefs/soundness-deopt-tokens.md)
- `Coverage` verdicts — [soundness-verdict-types.md](../../briefs/soundness-verdict-types.md)
- The ⊤ node (deopt teeth) — [soundness-top-node.md](../../briefs/soundness-top-node.md)

One hard sub-problem is carved out as a **named sub-spec** with its
interface defined here but its design deferred: the **deletion handler**
(the `DeletionHandler` trait, § Identity 2). A conservative default ships
with this measure. (The brief's other candidate sub-spec — per-language
residue detectors — is moot: identity 3 is descoped, see Non-goals.)

## The problem

Pipeline outputs are constructible without any accounting of what went in.
The proof is the deleted-file hole:

- Graph construction keys unresolved-import placeholder edges by the **raw
  specifier** (`FileId(intern("./b"))`,
  `crates/graph/src/reducer/pipeline.rs`, `SpecifierResolution::Unresolved`
  arm).
- The affected-set BFS (`crates/graph/src/affected.rs`) seeds deleted files
  by their **root-relative path** (`FileId(intern("src/b.ts"))`).

The two IDs never meet: `imported_by(src/b.ts)` finds nothing, dependents of
the deleted file are silently unselected, and — the deeper hole — `compute`
never checks that a seed matched *anything*. A changed path that corresponds
to no node contributes zero to the BFS and evaporates. Zero tests cover
deletion.

Fixing the keying fixes the instance. This design closes the **class**: no
output can leave the pipeline until every input is accounted for, checked
once, at a boundary no output path can bypass.

## Decisions (from brainstorm)

| # | Question | Decision |
|---|----------|----------|
| 1 | Scope | Isolated measure; siblings as interfaces; deletion handler as sub-spec |
| 2 | One seal or two | **Two-stage type-state**: `finalize` → `SealedGraph` (identity 1); only a `SealedGraph` can compute affected sets (identity 2) |
| 3 | Failure policy | **Finalize never fails.** Violations become `DeoptReason::ConservationViolation` → ⊤ → `mode: degraded`. Debug/CI builds hard-assert; release fails open to over-selection. No `ConservationError` in the API |
| 4 | Residue detector (identity 3) | **Dropped.** The parser is a trust assumption; runtime double-parsing bounds bugs only by the intersection of two implementations. Extraction-miss coverage moves offline (CI differential/fuzz, out of scope) |
| 5 | Watch mode | **Sealed transition**: `SealedGraph::apply_batch(delta, ledger) → SealedGraph`, re-checking identity 1 over the delta only. No unsealed graph exists in watch mode |
| 6 | Waivers | **No waiver mode, ever.** `SoundnessMode` is binary `sound \| degraded`. There is no sanctioned path to underselection |

## Architecture

### Placement

New module **`crates/graph/src/finalize/`** — not a new crate, because the
finalizer must see graph internals. Ledger/deopt internals live in the
sibling brief's soundness crate, which `graph` depends on. Rung-1 crate
topology already prevents output crates from reaching `graph` internals; one
rung-6 rule polices the intra-crate seam (§ Enforcement).

### Types

```rust
/// The only way to obtain a SealedGraph. Consumes pipeline builder state.
pub struct PipelineFinalizer { /* private */ }

impl PipelineFinalizer {
    /// Checks identity 1 (record conservation) per file. Never fails:
    /// violations are recorded into the ledger as ConservationViolation
    /// deopts. Returns the ledger for the query stage.
    pub fn finalize(self, ledger: SoundnessLedger) -> (SealedGraph, SoundnessLedger);
}

/// Wraps ImportGraph. No public constructor. Read-only accessors; no
/// DerefMut, no into_inner.
pub struct SealedGraph { /* private ImportGraph */ }

impl SealedGraph {
    /// Watch mode's only mutation path. Re-checks identity 1 over the
    /// delta files only (O(batch), not O(repo)).
    pub fn apply_batch(self, delta: GraphDelta, ledger: &mut SoundnessLedger) -> SealedGraph;

    /// Checks identity 2 (seed conservation). Consumes the ledger; the
    /// single birthplace of SoundnessReport.
    pub fn affected(&self, seeds: &ChangeSet, ledger: SoundnessLedger)
        -> (AffectedSet, SoundnessReport);

    /// For query-less consumers (inspect): seals the ledger into a report
    /// with identity 2 marked NotApplicable (not Held).
    pub fn report_only(&self, ledger: SoundnessLedger) -> SoundnessReport;

    /// Read-only graph access for inspect/explain/diagnose.
    pub fn graph(&self) -> &ImportGraph;
}
```

The type-state makes ordering a compile-time fact: an affected set cannot be
computed over an unconserved graph, and `soll inspect` holds a `SealedGraph`
without ever crossing the query seal — identity 2 genuinely does not apply
to it.

### Data flow (cold path)

```
parse/collect (ImportRecords produced per file)
  → reducer pipeline (edges + deopts accumulate; edges carry provenance)
  → PipelineFinalizer::finalize(ledger)      — identity 1, per file
  → SealedGraph
  → .affected(seeds, ledger)                 — identity 2, per seed
  → (AffectedSet, SoundnessReport)           — the only exit
```

## The conservation identities

### Identity 1 — import-record conservation

Every `ImportRecord` produced by parsing plus every collector
`ImportAction::Add` must be discharged as exactly one of: resolved edge,
external edge, or unresolved-placeholder edge **with** deopt.

Mechanics:

- Edges gain a provenance tag: `EdgeProvenance::Record(RecordId)` vs
  `EdgeProvenance::Synthetic(ReducerId)`. Synthetic edges (config edges,
  tsconfig deps — reducer-added, no syntactic record) are exempt; they are
  the additive out-of-band class.
- Checked per file in `finalize`/`apply_batch`:
  `records_produced == records_discharged_by_edges + records_discharged_by_deopts`,
  and the `RecordId` set partitions (no record discharged twice).
- Violation → `ConservationViolation { identity: RecordConservation, file, missing }`
  deopt.

This catches the current `Unresolved`-arm shape structurally: an unresolved
placeholder edge without an accompanying deopt is a conservation violation.

**Warm path — no new cache mechanism.** `CachedFileFact` already persists the
import records themselves, validated by content hash. Identity 1's inputs on
the warm path are those cached records; discharge happens at graph-build time
identically for cold and warm, so the check runs unchanged over whichever
record source fed the build. This spec adds **no** store schema fields.
(Persisted deopts are the deopt-tokens brief's schema concern.)

### Identity 2 — seed conservation

`ChangeSet` is a new input type replacing the bare `&[FileId]` +
`HashSet<String>` arguments of today's `compute_with_deps`: changed paths
**with their change kind** (added/modified/deleted, as discovery already
knows it) plus changed packages. Carrying the kind is what lets deletion be
a class instead of an accident.

Every entry in the `ChangeSet` must classify into exactly one of:

| Class | Meaning |
|-------|---------|
| `Node` | interned path matched a graph node — normal BFS seed |
| `Deleted` | change kind is deletion → handed to the `DeletionHandler` |
| `DeclaredIgnored(rule)` | matched discovery's existing filter surface (extension filters + exclude patterns in `DiscoveryOptions`, `crates/discovery/src/filter.rs`) — the *only* sanctioned way for a changed file to be a no-op, and it names the rule that matched |
| `Deopt` | none of the above → `ConservationViolation { identity: SeedConservation, path }` → ⊤ |

`DeclaredIgnored` introduces **no new config surface**: it reuses discovery's
user-visible filters (soll.toml / CLI flags). The change is only that
dropping a changed path must cite the filter rule, and the drop is counted in
the report — never a silent fall-through.

Changed packages (the `compute_with_deps` path) classify analogously:
`KnownExternal` (present in the external index, ≥0 importers is fine) or
`Deopt`.

The report carries per-class seed counts; a seed that matches nothing is
structurally impossible to ignore.

### Identity 3 — parser residue: **descoped**

Removed by decision 4. The parser's correctness is a trust assumption
(aggregate trusted-base rows T1/T2); a runtime second-parse only bounds bugs
by the intersection of two implementations. The extraction-miss class is
contained offline (CI fuzz / oxc-differential lanes, owned by the
shadow-validation effort) and is **out of scope** here. Enforcement rules
SF-5 and SF-7 are dropped accordingly.

## Failure policy

A conservation violation **is a deopt** — the pipeline deopting on itself.
One mechanism, no second error channel:

- **Release:** record `ConservationViolation` into the ledger → ⊤ taint →
  conservative over-selection → `mode: degraded` in the report. Never an
  outage, never silence.
- **Debug/tests:** `debug_assertions` turns any conservation deopt into a
  hard assert — no test suite can go green with one.
- **CI:** `xtask check_repo` (and the verify pipeline) fails on
  `mode: degraded`.

There is no `ConservationError` type in the public API. Programmatic
consumers read `report.mode`.

## SoundnessReport & output contract

```rust
#[serde(rename_all = "camelCase")]
pub struct SoundnessReport {
    /// sound    — both identities held, no deopts affected selection
    /// degraded — ≥1 deopt widened selection; selection is conservative
    pub mode: SoundnessMode,               // binary; derived, never set
    /// Held | Violated(count) | NotApplicable (identity 2 on inspect)
    pub identities: IdentityOutcomes,
    /// Per-class seed accounting (node/deleted/declaredIgnored/deopt + package classes)
    pub seeds: SeedAccounting,
    /// Deopt summary grouped by DeoptReason, with file/span where present
    pub deopts: Vec<DeoptSummary>,
}
```

`mode` derivation lives in one place, inside the seal: `degraded` iff any
selection-widening deopt was recorded, else `sound`.

**CLI envelope** (`crates/cli/src/output.rs`): `CliResponse<T>` gains a
required field — `pub soundness: SoundnessReport` — not `Option`, no
`skip_serializing_if`. Living on the envelope means every command carries it
uniformly and no new command can forget it. Commands that never touch the
pipeline emit a report with all identities `NotApplicable`. This is a
**breaking change** to the JSON contract; envelope tests update, and JSON
contract tests assert presence and shape per command.

**Human-readable output:** a one-line footer only when `mode != sound`:
`⚠ soundness: degraded — <reason summary> (run with --json for details)`.
Silence stays reserved for the sound case.

**napi/jni:** affected/graph return types gain the same non-optional report.
Per aggregate gap G7, the mechanism cannot cross the FFI, so each adapter
gets a contract test asserting it echoes `mode` into its own output. This is
the one conventional link in the chain — named and tested, not trusted.

## Sealing mechanics & migration

### Constructor removal (SF-1)

- `ImportGraph::new`/`default` → `pub(crate)`.
- `AffectedSet::compute`/`compute_with_deps` → private implementation details
  of `SealedGraph::affected`. `AffectedSet` keeps its read accessors.
- Trybuild compile-fail tests: `construct_import_graph_directly.rs`,
  `compute_affected_without_seal.rs`. Public-API snapshot locks the surface.

### Test backdoor (SF-4)

One sanctioned module: `soll_graph::test_support`, gated behind a
`test-support` cargo feature (not `#[cfg(test)]` — ~40 external test files
across 6 crates need it, and `#[cfg(test)]` doesn't cross crate boundaries).
Provides `sealed_for_test(graph: ImportGraph) -> SealedGraph`, deliberately
bypassing identity checks (unit tests build synthetic graphs with no
records/ledger). Policed by an xtask allowlist check: (a) the feature is
enabled only in `dev-dependencies`; (b) `test_support::` usage appears only
under `tests/` paths or allowlisted helper modules.

### DeletionHandler — named sub-spec interface

```rust
pub trait DeletionHandler {
    /// Classify a deleted path into BFS seeds. Must return at least
    /// DeletionOutcome::Deopt if it cannot produce sound seeds.
    fn handle(&self, deleted: &Path, graph: &ImportGraph) -> DeletionOutcome;
}
```

Shipped default: `ConservativeDeletion` — every deleted source file →
`DeoptReason::DeletedFile` → ⊤ → `degraded`. Sound, visible, and deliberately
coarse; the sub-spec (reverse specifier resolution / candidate-set keying)
replaces the default without touching the seal. This design guarantees
deletions are **classified**; the sub-spec makes them **precise**.

### Call-site migration (SF-2) — seven output paths

| Path | Change |
|------|--------|
| `cli` affected/explain/diagnose | `graph_builder.rs` returns `SealedGraph`; queries via `.affected()`; envelope gains report |
| `napi` graph_api | holds `SealedGraph`; return types gain report |
| `jni` | same |
| `nextest-soll` | consumes report; plumbing only |
| `xtask check_repo` | fails on `degraded` |
| `plugin/builtins/gha` | receives a `SealedGraph` handle via its context instead of raw graph access (path missed by the original brief) |
| watch mode | `apply_batch` sealed transitions per decision 5 |

### Test churn

~40 test files constructing `ImportGraph` directly migrate mechanically to
`test_support::sealed_for_test`. Conservation-specific tests use the real
finalizer with crafted ledgers — new tests, not migrations.

## Testing strategy

**Property tests (rung 7), in `crates/graph`:**

1. **Cold ≡ warm (SF-3):** identical repo state, cache-miss vs cache-hit →
   identical identity outcomes, `AffectedSet`, and report.
2. **Watch equivalence (SF-3, closes G9):** `finalize(final_state)` ≡
   `fold(apply_batch, finalize(initial), batches)` for arbitrary batch
   partitions of the same edit script.
3. **Seed totality:** every seed classifies into exactly one class; class
   counts sum to `|change_set|`. No seed evaporates.
4. **Record partition:** every `RecordId` discharged exactly once;
   `records == edge_discharges + deopt_discharges` per file.
5. **Mode derivation:** `degraded` ⟺ ≥1 selection-widening deopt.

**The founding regression test (integration):** create `a.ts → b.ts`, build,
delete `b.ts`, query affected. Assert (a) the seed classifies `Deleted` —
not silence; (b) with `ConservativeDeletion`, `a.ts` is affected and mode is
`degraded`. First deletion coverage in the repo. The deletion sub-spec later
tightens (b) without touching (a).

**Debug/CI teeth:** unit test via `catch_unwind` that a
`ConservationViolation` trips the debug assert. Release-mode
record-and-continue rides the `--release` CI lane the deopt-tokens brief
costs (DT-4) — one added case, no new lane.

## Enforcement

Rule IDs stable for the aggregate traceability matrix; dropped rules marked,
not renumbered.

| ID | Rule | Enforcement |
|----|------|-------------|
| SF-1 | No public constructors on `ImportGraph`/`AffectedSet`; `SealedGraph` only from `finalize`/`apply_batch` | Rung 2 visibility; rung 3 trybuild ×2; rung 4 API snapshot |
| SF-2 | All seven output paths cross the seal | Rungs 1–2 (no alternative API exists); rung 6: one rust_arkitect rule — `ImportGraph` mutation internals confined to `finalize/` |
| SF-3 | Identities 1–2 hold cold, warm, and across watch batches | Rung 7 property tests 1–4 |
| SF-4 | `test_support` backdoor only in dev-deps + allowlisted paths | Rung 8 xtask allowlist |
| SF-5 | *Dropped* — identity 3 removed | — |
| SF-6 | `SoundnessReport` non-optional in envelope + napi/jni; adapters echo `mode` | Rung 7 JSON contract tests; rung 8 FFI adapter contract tests |
| SF-7 | *Dropped* — with SF-5 | — |

## Non-goals (explicit)

- **No runtime parser self-checking.** Identity 3 removed; the parser is a
  trust assumption. Offline differential/fuzz testing is a separate,
  out-of-scope effort.
- **No waiver mechanism.** `SoundnessMode` is binary. This deliberately
  pushes back on the aggregate brief's T6 row and the oracles brief's
  "stamped waiver" language — if waivers resurface, that debate happens in
  the oracles brief against this decision, and the report schema takes a
  deliberate breaking change.
- **Deletion-handler correctness.** This design guarantees deleted files are
  classified, not that they are handled precisely. The precise handler is the
  named sub-spec.
- **Per-language anything.** The identities are language-agnostic: records
  are records regardless of source language.

## Interactions with sibling briefs

- **Deopt tokens (DT):** `finalize`/`affected` consume the ledger;
  `ConservationViolation` and `DeletedFile` become `DeoptReason` variants
  (taxonomy owned by DT). Deopt persistence for the warm path is DT's store
  schema concern (aggregate G4).
- **Top node (TN):** conservation deopts gain teeth via ⊤; this spec assumes
  ⊤ exists and defines only which deopts it must honor.
- **Verdict types (VT):** with identity 3 gone, this spec neither produces
  nor consumes `Coverage` verdicts; collectors' verdicts flow through the
  ledger independently.
- **Aggregate G3/G9:** the deletion classification and watch-equivalence
  property are this spec's answers to those interplay gaps; cold≡warm≡watch
  is a checked property, not a hope.
