# Design — Sealed Finalization & Conservation Identities

> Approved design from the brainstorm of
> [docs/briefs/soundness-sealed-finalization.md](../../briefs/soundness-sealed-finalization.md),
> revised after adversarial review (see Revision notes). Part of the
> soundness-by-construction family; cross-measure review in
> [soundness-aggregate-guarantees.md](../../briefs/soundness-aggregate-guarantees.md).

## Revision (2026-07-05)

The mode model is revised per the OC design and review resolutions.
`SoundnessMode` is `sound | unsound` (never `degraded`). What property 5
called `degraded` is now the report field `expanded: bool` with identical
semantics: `expanded` holds iff ≥1 selection-widening deopt was recorded.
`unsound` derivation is dormant until OC's `ProvisionAudit` lands (decision
B1). All references to `mode: degraded` in the spec body have been
re-pointed to `expanded: true` for widening semantics, with mode remaining
`sound | unsound`.

## Scope

**Isolated measure, siblings as given interfaces.** This spec designs the
sealed pipeline boundary and its conservation identities. It treats the
following as external interfaces defined by sibling briefs, specifying only
what the finalizer needs from them:

- `Deopt` / `DeoptReason` — [soundness-deopt-tokens.md](../../briefs/soundness-deopt-tokens.md)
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

## Decisions

| # | Question | Decision |
|---|----------|----------|
| 1 | Scope | Isolated measure; siblings as interfaces; deletion handler as sub-spec |
| 2 | One seal or two | **Two-stage type-state**: `finalize` → `SealedGraph` (identities 1a/1b); only a `SealedGraph` can compute affected sets (identity 2) |
| 3 | Failure policy | **Finalize never fails.** Violations become `DeoptReason::ConservationViolation` → ⊤ → conservative selection → `expanded: true`. Debug builds use `debug_assert!` on violations. Consumers are never failed; soll's own CI fails on violations and on *baseline deviations* (§ Failure policy) |
| 4 | Residue detector (identity 3) | **Dropped.** The parser is a trust assumption; runtime double-parsing bounds bugs only by the intersection of two implementations. Extraction-miss coverage moves offline (CI differential/fuzz, out of scope) |
| 5 | Watch mode | **Sealed transition**: `SealedGraph::apply_batch(delta) → SealedGraph`, re-checking identities over the delta only, with per-file deopt retraction. No unsealed graph exists in watch mode |
| 6 | Waivers | **No waiver mode, ever.** `SoundnessMode` is binary `sound \| unsound`. There is no sanctioned path to underselection. `unsound` derivation is dormant until OC's `ProvisionAudit` lands; selection widening is tracked via the `expanded` field |
| 7 | Ledger visibility | **Not public API.** The ledger is internal pipeline state; analysis sites see only a write-only facade (`ctx.deopt(reason, span)`); the read side exists only inside `finalize/` |
| 8 | Graph-cache fast path | **Persist the sealed outcome, trust the hash.** The cache stores sealed state (identity outcomes + per-file deopt map); loading reconstitutes a `SealedGraph` without re-checking. Round-trip property test + cache-format version contain the trust extension |
| 9 | `DeclaredIgnored` verification | **The seal re-runs the match itself** against filter rules passed as plain data, derived from the same `SollConfig` discovery used |
| 10 | Report placement | **In pipeline-command payloads via `Sealed<T>`**, not on the envelope. Non-pipeline commands have no soundness field. `SoundnessReport` has no public constructor at all |
| 11 | Refinement | **First-class sealed operation** `refine(record_id, edge)`: atomic placeholder-removal + deopt retraction (`ResolutionSucceeded`) + provenance-carrying edge insertion |

## Architecture

### Placement

New module **`crates/graph/src/finalize/`** — not a new crate, because the
finalizer must see graph internals. `Deopt`/`DeoptReason` live in the
sibling brief's soundness crate, which `graph` depends on. Rung-1 crate
topology already prevents output crates from reaching `graph` internals; one
rung-6 rule polices the intra-crate seam (§ Enforcement).

### Types

```rust
/// The only way to obtain a SealedGraph. Owns the pipeline's accounting
/// state (records, provenance, accumulated deopts) — no ledger type in
/// any public signature.
pub struct PipelineFinalizer { /* private */ }

impl PipelineFinalizer {
    /// Checks identity 1a (record conservation) and 1b (node coverage)
    /// per file. Never fails: violations are recorded as
    /// ConservationViolation deopts, absorbed into the seal.
    pub fn finalize(self) -> SealedGraph;
}

/// Graph + its accounting. The retained deopt map (keyed per file, plus an
/// enumerated Global scope) lives inside the seal — a sealed graph without
/// its deopts would be the under-taint bug. No public constructor, no
/// DerefMut, no into_inner.
pub struct SealedGraph { /* private: ImportGraph + deopt map + outcomes */ }

impl SealedGraph {
    /// Watch mode's only mutation path. Consumes self (old seal unusable
    /// after batch). The new seal is built by deconstructing self: the
    /// retained deopt map moves into the builder, delta files' entries are
    /// retracted during the move, then re-analysis merges in. Re-checks
    /// identities over the delta only (O(batch), not O(repo)).
    pub fn apply_batch(self, delta: GraphDelta) -> SealedGraph;

    /// Checks identity 2 (seed conservation). Per-query accounting is
    /// created internally and merged with retained graph deopts into a
    /// fresh report. `filters` is plain data derived from SollConfig;
    /// the seal re-runs ignore-rule matching itself.
    pub fn affected(&self, seeds: &ChangeSet, filters: &SeedFilters)
        -> (AffectedSet, SoundnessReport);

    /// For query-less consumers (inspect): mints a report with identity 2
    /// marked NotApplicable (not Held).
    pub fn report_only(&self) -> SoundnessReport;

    /// Read-only graph access for inspect/explain/diagnose.
    pub fn graph(&self) -> &ImportGraph;
}
```

Reports are mintable **only** by `SealedGraph` methods; all derivation logic
lives in one private module. The type-state makes ordering a compile-time
fact: an affected set cannot be computed over an unconserved graph, and
`soll inspect` holds a `SealedGraph` without ever crossing the query seal —
identity 2 genuinely does not apply to it.

### The write-only deopt facade

Collectors and reducers are registry-extensible, so their contexts are
quasi-public surface. They never see a ledger type: `CollectorContext` /
`ReducerContext` expose `fn deopt(&mut self, reason: DeoptReason, span: …)`
— record-only. Draining, counting, and mode derivation exist only inside
`finalize/`. The capability splits exactly along the trust boundary: sites
can record; only the seal can read. Enforced by the rung-4 API snapshot (no
ledger type in public signatures).

### Deopt binding and retraction

**Invariant: every graph-phase deopt is bound to the file whose analysis
produced it** (unresolved import → the *importing* file; unparseable jest
config → the config file). This makes retraction exact (`apply_batch` drops
the delta files' deopts before re-analysis), cache persistence per-file
(guarded by the same content hash as the facts), and watch equivalence a
pure function of per-file analysis state.

Three classes deliberately live outside the per-file map:

1. **Query-scoped deopts** (`DeoptScope::Query`): seed conservation,
   `DeletedFile` — bound to changed *paths*, which may not be graph nodes
   at all. Minted fresh per `affected()` call, **never persisted**.
   Identity-2 cold≡warm holds because derivation is deterministic
   recomputation per query, not persistence.
2. **`Global` scope** — a closed, enumerated list (`GlobalDeoptKind`:
   cache-format mismatch, discovery-backend degradation, collector disabled
   wholesale, …). No producing file; their rule is *reproduce-or-vanish per
   build*: every build and batch re-evaluates their producer, so
   equivalence holds. This scope maps 1:1 onto the scoped-⊤ registry the
   top-node brief plans (TN-4) — one shared scope taxonomy, not two.

The key is `DeoptScope::File(FileId) | Query | Global(GlobalDeoptKind)` — a
deopt that cannot name its file must name its query or enumerated global
kind.

### Data flow (cold path)

```
parse/collect (ImportRecords produced per file; sites record via ctx.deopt)
  → reducer pipeline (edges carry provenance; refine() for upgrades)
  → PipelineFinalizer::finalize()            — identities 1a + 1b, per file
  → SealedGraph (graph + retained deopts)
  → .affected(seeds, filters)                — identity 2, per seed
  → (AffectedSet, SoundnessReport)           — the only exit
```

## The conservation identities

### Identity 1a — import-record conservation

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
  and the `RecordId` set partitions (no record discharged twice). The
  finalizer builds a `HashMap<RecordId, DischargeState>` as records are
  produced/discharged during the run; the partition check compares counts
  and flags double/zero discharges. RecordIds are minted by the
  record-production path only.
- Violation → `ConservationViolation { identity: RecordConservation, file, missing }`
  deopt.

This catches the current `Unresolved`-arm shape structurally: an unresolved
placeholder edge without an accompanying deopt is a conservation violation.

**Language coverage (verified, and guarded).** The Rust/Kotlin/PHP builtins
are `SpecifierReducer`s — they answer resolution questions; the *central*
pipeline path turns records into edges for all languages. Identity 1a
therefore covers every language uniformly today. Norm, stated: **language
import edges must flow through the specifier-resolution path; synthetic
provenance is reserved for out-of-band relationships.** Executable check:
per-language **non-vacuity fixture tests** (rung 7) assert
`records_produced > 0` and discharge occurred — a language whose edges
silently leave the record path turns its fixture red (vacuous truth is the
quietest failure mode).

**Refinement (aggregate G5).** A later pass that succeeds where an earlier
one failed upgrades a placeholder through one sealed operation:

```rust
// Internal to the pipeline; raw remove_edge on record-carrying edges
// does not exist outside this API.
fn refine(&mut self, record_id: RecordId, resolved: FileEdge);
```

Atomically: remove placeholder edge, retract the paired deopt (accounted as
`ResolutionSucceeded` — refinement is semantically a prune and must be
justified, not silent), insert the real edge carrying the same `RecordId`.
The partition check only ever sees legal states; the report can surface
"n imports initially unresolved, later refined." Planning-time audit:
determine whether any current builtin replaces placeholder edges; if none,
`refine` lands with its first consumer arriving later.

### Identity 1b — node coverage

**Every discovered file has a graph node, even with zero edges.** The seed
classification's `Node` class leans entirely on this invariant.
`base_build.rs` already guarantees it by construction (nodes added for all
facts, then for all discovered files without facts) — but it is one
refactor away from silently breaking, so `finalize` checks it: discovered
files ⊆ graph nodes, O(files), one hash lookup each. Violation → the same
`ConservationViolation` machinery. This also covers the graph-cache path (a
cache that loads fewer nodes than discovered files fails the same check).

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
| `DeclaredIgnored(rule)` | matched an ignore rule — **verified by the seal itself**, see below |
| `Deopt` | none of the above → `ConservationViolation { identity: SeedConservation, path }` → ⊤ |

**`DeclaredIgnored` is verified, not trusted.** The ignore rules (extension
allowlist + exclude patterns) live in discovery config; `affected()`
receives them as **plain data** (`SeedFilters`: extension list + glob
patterns — no crate dependency on `discovery`) and re-runs the match
itself. Callers hand over facts, not conclusions. `SeedFilters` must be
derived from the same `SollConfig` object discovery used — single source,
no drift. Matching a handful of changed paths against a few globs is
negligible.

Changed packages classify analogously: `KnownExternal` (present in the
external index; ≥0 importers is fine) or `Deopt`.

The report carries per-class seed counts; a seed that matches nothing is
structurally impossible to ignore.

### Identity 3 — parser residue: **descoped**

Removed by decision 4. The parser's correctness is a trust assumption
(aggregate trusted-base rows T1/T2); a runtime second-parse only bounds
bugs by the intersection of two implementations. The extraction-miss class
is contained offline (CI fuzz / oxc-differential lanes, owned by the
shadow-validation effort) and is **out of scope** here. Enforcement rules
SF-5 and SF-7 are dropped accordingly.

## Failure policy

A conservation violation **is a deopt** — the pipeline deopting on itself.
One mechanism, no second error channel, and no `ConservationError` type in
any API. The teeth differ by audience:

**For consumers: informational, never fatal.** Finalize has an infallible
signature (no `Result`). In release builds, violations record
`ConservationViolation` → ⊤ taint → conservative selection → `expanded:
true` (selection widening). Mode remains `sound` (or `unsound` once
`ProvisionAudit` lands). Never an outage, never silence.

**For ourselves: two teeth, both rung 8.**

1. `ConservationViolation` always fails: in debug/CI builds, `debug_assert!`
   panics — the panic is the bug-surfacing mechanism for developers, not a
   user-facing error path. Any occurrence in `check_repo` fails CI
   regardless of baseline — there is no "expected" violation.
2. `check_repo` gains **per-repo soundness baselines**: each pinned OSS
   repo carries its expected deopt summary (counts per `DeoptReason`,
   expected mode/expanded state). CI fails on *deviation in either
   direction* — worse means a soll regression (including
   honest-conservatism regressions, e.g. previously-resolvable imports
   becoming unresolved); better means the baseline must be deliberately
   updated (snapshot-test semantics). "Expanded" is never the trigger;
   *unexpected* expansion is. The baselines double as the longitudinal
   ⊤-density record the aggregate's G8 measurement plan needs.

## SoundnessReport & output contract

```rust
#[serde(rename_all = "camelCase")]
pub struct SoundnessReport {
    /// sound | unsound — binary mode; derived, never set
    pub mode: SoundnessMode,
    /// true iff ≥1 selection-widening deopt was recorded (conservative selection)
    pub expanded: bool,
    /// Per-identity: Held | Violated(count) | NotApplicable
    pub identities: IdentityOutcomes,
    /// Per-class seed accounting (node/deleted/declaredIgnored/deopt + package classes)
    pub seeds: SeedAccounting,
    /// Deopt summary grouped by DeoptReason, with file/span where present;
    /// includes refinement accounting (ResolutionSucceeded counts)
    pub deopts: Vec<DeoptSummary>,
}
```

`mode` and `expanded` derivation lives in one private module inside the
seal: `expanded` is true iff any selection-widening deopt was recorded;
`mode` is `sound` (or `unsound` once `ProvisionAudit` integration lands).

**Placement: pipeline-command payloads, not the envelope.** `SoundnessReport`
has **no public constructor** — not even a "not run" escape hatch — so the
envelope cannot require it universally. Instead:

```rust
/// Payload wrapper for pipeline commands. Constructing it requires a
/// SoundnessReport, and reports only come from the seal — the natural way
/// to build a pipeline payload is the correct way.
pub struct Sealed<T> {
    pub data: T,
    pub soundness: SoundnessReport,
    _seal: (),  // makes external construction impossible
}
```

Pipeline commands (`affected`, `inspect`, `explain`, `diagnose`) emit
`CliResponse<Sealed<…>>`; their JSON carries `data.soundness` as a required
field. Non-pipeline commands (`--version`, cache utilities) have **no**
soundness field — absent because *not applicable*, not optional because
someone might forget. Residual risk (a future pipeline command hand-rolling
a payload without the wrapper) is contained by per-command JSON contract
tests (rung 7) asserting `data.soundness` presence and shape; adding a new
pipeline command to that list is part of its definition of done. `CliResponse`
itself is untouched — the breaking change shrinks to pipeline payloads.

**Human-readable output:** a one-line footer only when `expanded == true`:
`⚠ soundness: selection expanded — <reason summary> (run with --json for details)`.
Silence stays reserved for the `!expanded` case.

**napi/jni:** affected/graph return types gain the same non-optional report
via the `Sealed<T>` shape. Per aggregate gap G7, the mechanism cannot cross
the FFI, so each adapter gets a contract test asserting it echoes `mode`
into its own output. This is the one conventional link in the chain — named
and tested, not trusted.

## Sealing mechanics & migration

### Constructor removal (SF-1)

- `ImportGraph::new`/`default` → `pub(crate)`.
- `AffectedSet::compute`/`compute_with_deps` → private implementation
  details of `SealedGraph::affected`. `AffectedSet` keeps its read
  accessors.
- Trybuild compile-fail tests: `construct_import_graph_directly.rs`,
  `compute_affected_without_seal.rs`. Public-API snapshot locks the surface
  (including: no ledger type, no report constructor).

### The graph-cache fast path (decision 8)

Warm no-change runs load a complete pre-reducer `ImportGraph` from disk
(`graph_from_cached`) and skip facts collection. Identities are checked at
seal time (cold build); warm load reconstitutes and **trusts** persisted
outcomes under the content hash. The cold≡warm CI property (test 1/6) is
the cross-check; warm load does not re-check identities.

**The cache persists the sealed outcome:** SF's plan owns the complete
`GraphCacheFile` schema change — sealed identity outcomes, the per-file
deopt map with **FULL `DeoptReason` payloads** (resolution A1), and a
per-node `AnalysisOrigin` bit (consumed by VT's coverage re-derivation;
included here so the graph-cache format changes once). Store schema bump,
cache-format version. Loading reconstitutes a `SealedGraph` directly —
sealed when written, integrity carried by the existing content-hash
validation.

This is an explicit trust extension: *serialization of sealed state* joins
the trusted base (aggregate T8), contained by (a) the cache-format version
gate and (b) a **round-trip property test**: `seal → write → load ≡ seal`
(graph, deopt map, outcomes, and subsequent `affected()` results all
identical). The threat identity 1a targets — construction-time unaccounted
records — exists where records meet edges, which is the build path; a cache
round-trip adds serializer bugs, which the dedicated property test catches
more directly than an O(edges) re-check on every warm start would.

### Test backdoor (SF-4)

One sanctioned module: `soll_graph::test_support`, gated behind a
`test-support` cargo feature (not `#[cfg(test)]` — ~40 external test files
across 6 crates need it, and `#[cfg(test)]` doesn't cross crate
boundaries). Named helpers make the migration genuinely mechanical:

- `sealed_for_test(graph: ImportGraph) -> SealedGraph` — bypasses identity
  checks (unit tests build synthetic graphs with no records).
- `ChangeSet::modified(&[FileId]) -> ChangeSet` — wraps bare id lists with
  kind `Modified`.
- `SeedFilters::permissive()` — matches nothing as ignored.

Policed by an xtask allowlist check: (a) the feature is enabled only in
`dev-dependencies`; (b) `test_support::` usage appears only under `tests/`
paths or allowlisted helper modules.

### DeletionHandler — named sub-spec interface

```rust
pub trait DeletionHandler {
    /// Classify a deleted path into BFS seeds. Must return at least
    /// DeletionOutcome::Deopt if it cannot produce sound seeds.
    fn handle(&self, deleted: &Path, graph: &ImportGraph) -> DeletionOutcome;
}
```

Shipped default: `ConservativeDeletion` — every deleted source file →
`DeoptReason::DeletedFile` (query-scoped) → ⊤ → `expanded: true`. Sound, visible,
and deliberately coarse; the sub-spec (reverse specifier resolution /
candidate-set keying) replaces the default without touching the seal. This
design guarantees deletions are **classified**; the sub-spec makes them
**precise**.

### Call-site migration (SF-2) — six output paths

| Path | Change |
|------|--------|
| `cli` affected/explain/diagnose | `graph_builder.rs` returns `SealedGraph`; queries via `.affected()`; payloads become `Sealed<T>` |
| `napi` graph_api | holds `SealedGraph`; return types gain report |
| `jni` | same |
| `nextest-soll` | consumes report; plumbing only |
| `xtask check_repo` | fails on violations + baseline deviations (§ Failure policy) |
| watch mode | `apply_batch` sealed transitions with retraction (decision 5) |

The gha builtin needs no output-path work: its production code is a
*projection* consuming the already-computed graph and affected set via
`ProjectionContext` — downstream of the seal by construction. Its
`ImportGraph::new` / `AffectedSet::compute` uses are `#[cfg(test)]`-only
and migrate with the rest of the test churn.

### Test churn

~40 test files constructing `ImportGraph` directly migrate to the
`test_support` helpers above. Conservation-specific tests use the real
finalizer with crafted inputs — new tests, not migrations.

## Testing strategy

**Property tests (rung 7):**

| # | Property | Home |
|---|----------|------|
| 1 | **Cold ≡ warm:** identical repo state, cache-miss vs cache-hit → identical identity outcomes, `AffectedSet`, report | `crates/integration-tests` (crosses `store`) |
| 2 | **Watch equivalence:** `finalize(final_state)` ≡ `fold(apply_batch, finalize(initial), batches)` for arbitrary batch partitions — passes only if retraction is exact | `crates/graph` |
| 3 | **Seed totality:** every seed classifies into exactly one class; class counts sum to `|change_set|` | `crates/graph` |
| 4 | **Record partition:** every `RecordId` discharged exactly once, including across `refine()` | `crates/graph` |
| 5 | **`expanded` derivation:** `expanded` ⟺ ≥1 selection-widening deopt | `crates/graph` |
| 6 | **Cache round-trip:** `seal → write → load ≡ seal` (decision 8's containment) | `crates/integration-tests` |
| 7 | **Non-vacuity per language:** fixture per language asserts `records_produced > 0` and discharge occurred | `crates/integration-tests` |

**The founding regression test (integration):** create `a.ts → b.ts`,
build, delete `b.ts`, query affected. Assert (a) the seed classifies
`Deleted` — not silence; (b) with `ConservativeDeletion`, `a.ts` is
affected and `expanded: true`. First deletion coverage in the repo. The
deletion sub-spec later tightens (b) without touching (a).

**Debug/CI teeth:** unit test via `catch_unwind` that a
`ConservationViolation` trips the debug assert. Release-mode
record-and-continue rides the `--release` CI lane the deopt-tokens brief
costs (DT-4) — one added case, no new lane. Baseline machinery for
`check_repo` is new rung-8 work (expected-deopt-summary files per pinned
repo, snapshot-update workflow).

## Enforcement

Rule IDs stable for the aggregate traceability matrix; dropped rules
marked, not renumbered.

| ID | Rule | Enforcement |
|----|------|-------------|
| SF-1 | No public constructors on `ImportGraph`/`AffectedSet`/`SoundnessReport`; `SealedGraph` only from `finalize`/`apply_batch`/cache-load; no ledger type in public API | Rung 2 visibility; rung 3 trybuild ×2; rung 4 API snapshot |
| SF-2 | All six output paths cross the seal | Rungs 1–2 (no alternative API exists); rung 6: one rust_arkitect rule — `ImportGraph` mutation internals (incl. raw edge removal) confined to `finalize/` + the `refine` door |
| SF-3 | Identities hold cold, warm, and across watch batches | Rung 7 property tests 1, 2, 4, 6 |
| SF-4 | `test_support` backdoor only in dev-deps + allowlisted paths | Rung 8 xtask allowlist |
| SF-5 | *Dropped* — identity 3 removed | — |
| SF-6 | `SoundnessReport` required in every pipeline-command payload (`Sealed<T>`); adapters echo `mode` | Rung 7 per-command JSON contract tests; rung 8 FFI adapter contract tests |
| SF-7 | *Dropped* — with SF-5 | — |
| SF-8 | Language import edges flow through the specifier-resolution path (identity 1a non-vacuous per language) | Rung 7 non-vacuity fixtures (property test 7) |
| SF-9 | `check_repo` soundness baselines: violations always fail; deviations fail in either direction | Rung 8 (baseline files + snapshot-update workflow) |
| SF-10 | Placeholder-edge removal exists only via the sealed refine door | Rung 2 (visibility: raw remove on record-carrying edges is private to finalize/); rung 3 trybuild (external call to remove a record edge fails); rung 6 (SF-2 arkitect rule extended) |

## Non-goals (explicit)

- **No runtime parser self-checking.** Identity 3 removed; the parser is a
  trust assumption. Offline differential/fuzz testing is a separate,
  out-of-scope effort.
- **No waiver mechanism.** `SoundnessMode` is binary. This deliberately
  pushes back on the aggregate brief's T6 row and the oracles brief's
  "stamped waiver" language — if waivers resurface, that debate happens in
  the oracles brief against this decision, and the report schema takes a
  deliberate breaking change.
- **Deletion-handler correctness.** This design guarantees deleted files
  are classified, not that they are handled precisely. The precise handler
  is the named sub-spec.
- **No per-language identity logic.** The identities are language-agnostic
  because all languages' import edges flow through one record→edge path —
  verified today, guarded by SF-8.

## Interactions with sibling briefs

- **Deopt tokens (DT):** analysis sites discharge through the context
  facade (`ctx.deopt`), which is this spec's narrowing of DT's ledger
  surface — `SoundnessLedger` never appears in public API. Deopt *storage*
  binding (`DeoptScope::File | Global`) is defined here; the `DeoptReason`
  taxonomy (incl. `ConservationViolation`, `DeletedFile`,
  `ResolutionSucceeded` accounting) is owned by DT. Warm-path deopt
  persistence lands in the graph cache per decision 8, superseding DT's
  open question 2 for graph-scoped deopts (aggregate G4).
- **Top node (TN):** conservation deopts gain teeth via ⊤; the
  `GlobalDeoptKind` enumeration and TN's scoped-⊤ registry (TN-4) are one
  shared taxonomy, not two.
- **Verdict types (VT):** with identity 3 gone, this spec neither produces
  nor consumes `Coverage` verdicts; collectors' verdicts flow through the
  deopt facade independently.
- **Aggregate G3/G5/G8/G9:** deletion classification (G3), the sealed
  `refine` door (G5), `check_repo` baselines as the ⊤-density record (G8),
  and the watch-equivalence property (G9) are this spec's answers to those
  interplay gaps.

## Revision notes

Adversarial review (2026-07-02) found and fixed: ledger lifecycle didn't
compose for watch/multi-query (→ decisions 5/7: absorb into seal, per-file
binding + retraction, write-only facade); CI-fails-on-degraded conflated
soll bugs with honest conservatism (→ baseline policy, SF-9); the
graph-cache fast path was unsealed and contradicted the no-schema-change
claim (→ decision 8, SF-3 test 6); `DeclaredIgnored` trusted the caller
(→ decision 9); the node-coverage invariant was unstated (→ identity 1b);
report-on-envelope contradicted no-public-constructor (→ decision 10,
`Sealed<T>`); refinement/G5 was unaddressed (→ decision 11); identity 1a's
language coverage was unverified (→ verified + SF-8); gha was
mischaracterized as an output path (test-only usage); test migration
lacked named helpers; property-test placement crossed crate boundaries.
