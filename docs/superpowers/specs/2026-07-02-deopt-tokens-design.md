# Design — Deopt Recording: Receipts, Obligations & the Soundness Write Path

> Approved design from the brainstorm of
> [docs/briefs/soundness-deopt-tokens.md](../../briefs/soundness-deopt-tokens.md).
> Part of the soundness-by-construction family; cross-measure review in
> [soundness-aggregate-guarantees.md](../../briefs/soundness-aggregate-guarantees.md).
> Binding interface constraints inherited from the approved
> [sealed-finalization design](2026-07-02-sealed-finalization-design.md).

## Revision (2026-07-05)

Mode model revised per resolution B1: `mode: sound | unsound` + `expanded: bool`
replace the never-shipped `degraded`. The airbag path (decision 3: failure
containment) yields ⊤ → conservative selection → `expanded: true` while
the mode stays `sound` — over-selection keeps the no-miss guarantee.
`unsound` derivation is dormant until OC's `ProvisionAudit` lands. All
`mode: degraded` references in this spec now read `expanded: true` with
`mode: sound` retained.

## Scope

This design defines the **write path** of soundness accounting: how deopts
are recorded, what forces sites to record them, the `DeoptReason` taxonomy
and its extension process, concurrency under rayon, persistence of
fact-phase deopts, and failure containment when soll's own plumbing loses
accounting data.

It treats the sealed-finalization spec as fixed:

- The **read side** (draining, counting, mode derivation, retraction
  bookkeeping) lives only inside `crates/graph/src/finalize/`. No
  ledger-shaped type appears in any public API.
- Analysis sites see exactly the approved facade: `ctx.deopt(reason, span)`.
- Deopt binding is `DeoptScope::File(FileId) | Global(GlobalDeoptKind)`;
  retraction is per-file; graph-phase persistence rides `GraphCacheFile`
  (SF decision 8). This design settles the remaining persistence question:
  fact-phase deopts ride `CachedFileFact`.
- There is no waiver mode; failure direction is always over-selection.

Sibling interfaces: `Coverage` verdicts
([soundness-verdict-types.md](../../briefs/soundness-verdict-types.md))
will consume the `DeoptReceipt` type defined here; the `GlobalDeoptKind`
enum is one shared taxonomy with the top-node brief's scoped-⊤ registry
(TN-4).

## Context that shaped this design

- **The brief predates the facade.** Its drop-bomb assumed analysis sites
  construct tokens and must hand them to a ledger. Under the approved
  facade, recording happens *at the call* — there is never an undischarged
  token in analysis code, so the original drop-bomb solves a problem that
  no longer exists. This design inverts it (receipts) and demotes the bomb
  to internal defense-in-depth.
- **Shadow validation has executed** (branch
  `feature/soundness-shadow-validation`, SHADOW-010): 118 changes across 5
  repos produced exactly one underselection miss, tagged free-form
  `missing-deopt` (trpc undici lockfile bump). There is **no formal
  miss-tag taxonomy artifact** — so the `DeoptReason` enum is designed
  from the codebase's actual bail sites and becomes the canonical
  vocabulary; the shadow corpus maps onto it retroactively.
- **The codebase already solves the concurrency problem.** Facts
  extraction (the only parallel phase) gives each rayon task a per-file
  local `Interner` + `DiagnosticBag`, merged sequentially
  (`crates/facts/src/collection.rs`). The reducer pipeline holds
  `&mut ImportGraph` — sequential by construction. Deopts follow the same
  shape.

## Decisions

| # | Question | Decision |
|---|----------|----------|
| 1 | Does the token type survive under the facade? | **Receipts + internal bomb.** `ctx.deopt` records immediately and returns a zero-sized `#[must_use]` `DeoptReceipt` (proof-of-recording). Bail-shaped values demand the receipt at construction (rung 2). The `Deopt` token survives crate-privately as a drop-bomb guarding internal plumbing only |
| 2 | Ledger concurrency under rayon | **No concurrent ledger exists.** Per-file `DeoptSink`s live inside rayon tasks (fact phase) or the sequential reducer pipeline (graph phase); the existing sequential merge phase folds them. The file is the shard |
| 3 | Release-mode loss recording | **Airbag: atomic counter + capped detail buffer + stderr courtesy line.** The next seal drains both into `GlobalDeoptKind::InternalAccountingLoss` → ⊤ → `mode: degraded`. No thread-local ledger, no handle-carrying tokens |
| 4 | Adoption forcing | **Framework obligations.** Opaque syntactic constructs are enumerated centrally by framework-owned detectors; every instance must be claimed (span-covered by a record/action) or it **auto-deopts**. Unhandled-by-default; forgetting over-selects, never under-selects |
| 5 | Taxonomy structure | Closed enum with typed payloads; every variant declares a stable kebab-case `tag()` via exhaustive match — the report grouping key and DT-6 join key |
| 6 | Source locations | Every deopt carries `Option<SourceLocation>` (span + 1-based line/col), **resolved at mint time** against the exact content the cache hash guards. Fact phase resolves from `ctx.source`; graph phase via one-off VFS read with span-only degradation |
| 7 | Taxonomy extension process | **Enum-canonical, generated inventory.** `DeoptReason::all_tags()` feeds `check-arch`: tags unique, kebab-case, append-only vs a checked-in snapshot; shadow miss tags must be drawn from the taxonomy or `"unclassified"`, which fails CI until resolved |
| 8 | DiagnosticBag | **Separate concerns, derived rendering.** Soundness-overlapping `ErrorCode` variants are deleted; user-facing soundness output derives from the sealed deopt map at output time. `DiagnosticBag` survives for non-soundness, render-only notices |

## Architecture

### Placement

New crate **`crates/soundness`** (`soll-soundness`), per the aggregate's
rung-1 topology. It holds `DeoptReason`, `GlobalDeoptKind`, `DeoptScope`,
`SourceLocation`, `Deopt` (crate-private), `DeoptReceipt`, `DeoptSink`,
`Obligation`/`OpaqueConstruct`, and the loss airbag. It depends only on
`soll-core`. `facts` and `graph` depend on it. The crate exports
**reasons, receipts, and sinks — never readers**: draining and mode
derivation exist only inside `crates/graph/src/finalize/` per SF
decision 7.

### Core types

```rust
/// Zero-sized proof that a deopt was recorded. Only sinks mint it;
/// private field, no Clone/Copy — one receipt cannot justify two bails.
#[must_use = "attach to the bail-shaped value or discard explicitly with `let _ =`"]
pub struct DeoptReceipt(());

/// One recorded deopt. Crate-private: analysis code never holds one.
/// Drop-bombed (§ Failure containment): an undischarged drop is a soll
/// bug in the plumbing between sink and seal, never a user error.
pub(crate) struct Deopt {
    reason: DeoptReason,
    scope: DeoptScope,                 // File(FileId) | Global(GlobalDeoptKind)
    location: Option<SourceLocation>,  // resolved at mint time
    discharged: bool,
}

/// A resolved source location. Mint-time resolution is correctness, not
/// convenience: persisted locations were resolved against the exact
/// content the guarding cache hash covers, so warm runs never render
/// stale positions. line/column are 1-based, matching the existing
/// Diagnostic::with_location convention.
pub struct SourceLocation { pub span: Span, pub line: u32, pub column: u32 }

/// Per-file write-only accumulator. Single-threaded by construction —
/// it lives inside one rayon task (fact phase) or the sequential reducer
/// pipeline (graph phase). No locks, no Send requirement.
pub struct DeoptSink { /* file: FileId, deopts: Vec<Deopt>, … */ }

impl DeoptSink {
    /// The only public write API. Records immediately, resolves the span
    /// to line/col, returns proof.
    pub fn deopt(&mut self, reason: DeoptReason, span: Option<Span>) -> DeoptReceipt;
}
```

### Facade wiring

- `CollectorContext` gains a `DeoptSink` field and a delegating
  `pub fn deopt(&mut self, reason, span) -> DeoptReceipt`.
  `FactCollector::collect` changes to take `&mut CollectorContext`
  (mechanical churn across ~20 collectors; AST fields stay shared
  borrows).
- `ReducerContext` gains the same method, backed by a per-file sink keyed
  by the file being reduced. PR later renames/narrows `ReducerContext`
  into `AdditiveCtx`; the `ctx.deopt` facade carries over unchanged — PR
  is sequenced strictly after DT.
- Analysis sites see exactly the SF-approved surface — `ctx.deopt(reason,
  span)` — and nothing else.

### Receipt-demanding constructors (the compile-time half of identity 1a)

```rust
impl ImportGraph {
    /// The only way to create an EdgeKind::Unresolved edge. Consumes a
    /// DeoptReceipt: an unresolved placeholder edge without a recorded
    /// deopt is unrepresentable. The receipt is proof, consumed, not
    /// stored.
    pub(crate) fn add_unresolved_edge(
        &mut self, from: FileId, placeholder: FileId,
        spec: InternId, receipt: DeoptReceipt,
    );
}
```

The fence is explicit and staged: **Stage 1 (DT ships):**
`ImportGraph::add_edge` becomes `pub(crate)` to the graph crate;
`EdgeKind::Unresolved` edges are constructible only via
`add_unresolved_edge(receipt)` inside the graph crate; reducers cannot
call `add_edge` directly. An interim `rust_arkitect` rule pins existing
`add_edge` callers to prevent new call-sites before the full fence lands.
**Stage 2 (PR lands):** reducers reach the graph only through PR's
additive context (`AdditiveCtx` — cross-reference PR-1/PR-4), which
exposes `add_unresolved_edge` but not `add_edge`. The central `Unresolved
| Skip` arm in `reducer/pipeline.rs` mints `UnresolvedSpecifier` and
threads the receipt — one site, uniform across languages (SF-8). VT's
`Coverage::Partial` will demand the same receipt type when it lands; this
crate just exports it.

## Obligations: deopt-by-default for unhandled constructs

No token mechanism can force a site to *recognize* its own bail — the
`if let`-and-silently-skip pattern constructs nothing and touches no
soundness API. Recognition therefore moves to the framework, and the
default direction inverts: **an opaque construct is deopted unless
something affirmatively claims it.**

The constructs that hide dependencies are a small, enumerable set of
syntactic classes, and enumerating *instances* of a syntactic class is
grep-dumb and exhaustive by AST definition — oxc yields every
`ImportExpression` whether anyone looks or not.

```rust
/// Syntactic classes known to hide dependencies. Closed, curated enum
/// (see the over-selection budget below).
pub enum OpaqueConstruct {
    DynamicImport,            // every ImportExpression node
    RequireCall,              // every require(...) call expression
    ConfigFile(ConfigKind),   // file-level: matched a registered data_file_filter
}

/// A liability minted by framework detectors — never by collectors.
/// Two exits: claimed, or auto-deopted. There is no third state.
pub struct Obligation { construct: OpaqueConstruct, span: Span }

/// One detector per language, in one reviewed module
/// (crates/facts/src/obligations/). Deliberately dumb: enumerate every
/// instance of the class, zero judgment.
pub(crate) trait OpaqueConstructDetector {
    fn detect(&self, ast: &AstContext<'_>) -> Vec<Obligation>;
}
```

Per-file pass (inside the existing rayon task):

```
1. core parse         → ImportRecords (literal dynamic imports already extracted today)
2. framework detectors → ObligationSet for the file
3. collectors run      → CollectorOutput (actions with spans, unchanged API)
4. reconcile:
     obligation span-covered by any ImportRecord / ImportAction::Add → discharged
     obligation remaining → AUTO-DEOPT
        sink.deopt(UnhandledOpaqueConstruct { construct }, span)
```

Claiming is span-based and needs no new collector API — `ImportAction::Add
{ span }` and `ImportRecord` spans already exist. **Claim semantics,
exactly:** a claim span `C` matches obligation `O` when `C ⊆ O` (an
extractor pointed inside the construct, e.g. a specifier literal inside
its `ImportExpression`) or `O ⊆ C` (an action span covering the
construct). Each claiming span discharges **at most one** obligation —
the smallest matching one, ties broken by the total order
`(span_len, start_offset, obligation_index)`. **Zero-width claim spans
discharge nothing** (a zero-width obligation can only auto-deopt). This
makes ambiguity err toward over-selection: a single action spanning two
`import()` expressions discharges one and deopts the other, never silently
absorbs both. The DT-8 property test asserts this exact order.

`ConfigFile` obligations reconcile at the pipeline level, with the two
failure modes kept distinct: a file matching a registered
`data_file_filter` whose parse **fails** auto-deopts
`unparseable-config`; one whose parse **succeeds but no collector
claims it** auto-deopts `unhandled-config-file`. Collectors never see
either failure path.

### What this buys

| Scenario | Before | With obligations |
|---|---|---|
| `if let` silently skips non-literal `import(expr)` | silent under-selection | auto-deopt (over-selects, reported) |
| Collector deleted entirely | silent under-selection | auto-deopt |
| Collector handles the pattern | precise edge | claim discharges; no deopt |
| Someone forgets to claim | n/a | spurious deopt → over-selection → visible in `check_repo` baselines (SF-9) |

Forgetting anything in collector-land fails safe and loud. The trusted
surface shrinks from "every collector author's diligence at every site" to
the detector module + reconciler — small, central, fixture-tested.

This is, in effect, **identity 0** — construct conservation, one level
below SF's identity 1a (records → edges). It runs entirely pre-seal inside
the per-file pass; `finalize` sees its output as ordinary per-file deopts.
No SF interface changes.

### The over-selection budget (curation rule)

A construct class may join the detector list only if unclaimed instances
are rare enough that auto-deopting them is tolerable. The initial list is
exactly the three classes above, TS-first. **Rust macro invocations are
explicitly excluded** — auto-deopting `println!` would ⊤ the world; macros
stay verdict-side (`MacroGeneratedCode` via `ctx.deopt`) until a claim set
exists (the `rust_macro_use` whitelist is the natural candidate). Adding a
class = enum variant + detector arm + non-vacuity fixture + a measured
deopt-density check on the `check_repo` corpus, recorded in the PR
(DT-10).

## The `DeoptReason` taxonomy

Closed enum, typed payloads, stable kebab-case `tag()` via exhaustive
match (a new variant cannot dodge declaring a tag — it does not compile).
Payloads carry *what varies*; the tag carries *what groups*.

| Variant | Tag | Scope / persistence | Producer |
|---|---|---|---|
| `UnhandledOpaqueConstruct { construct }` | `unhandled-dynamic-import`, `unhandled-require-call`, `unhandled-config-file` | File / `CachedFileFact` | obligation reconciler |
| `ParseFailure` | `parse-failure` | File / `CachedFileFact` | extraction pipeline |
| `OversizedFile` | `oversized-file` | File / `CachedFileFact` | extraction pipeline |
| `UnparseableConfig { kind }` | `unparseable-config` | File / `CachedFileFact` | `ConfigFile` obligation path |
| `MacroGeneratedCode` | `macro-generated-code` | File / `CachedFileFact` | `rust_macro_use` via `ctx.deopt` |
| `KnownUnsupported { construct }` | `known-unsupported` (+ per-site `detail`) | File / `CachedFileFact` | stamped non-goals (aggregate T5): `EnvFile`, `BuildScriptOutput`, `IncludeMacro`, `AmbientDeclarationMerge` |
| `UnresolvedSpecifier { specifier }` | `unresolved-specifier` | File / `GraphCacheFile` | central `Unresolved` arm, receipt-paired |
| `ResolutionSucceeded { specifier }` | `resolution-succeeded` | File / `GraphCacheFile` | `refine()` retraction accounting (SF decision 11); mode-neutral accounting record — excluded from `expanded` derivation (does not widen selection), `taint_effect() = None` when TN lands; documents a retraction |
| `ConservationViolation { identity, detail }` | `conservation-violation-record`, `conservation-violation-seed`, `conservation-violation-node`, `conservation-violation-taint` | File or query | the finalizer (SF identities) |
| `DeletedFile` | `deleted-file` | Query / never persisted | `ConservativeDeletion` (SF) |

`GlobalDeoptKind` (closed enum, one shared registry with TN-4):
`InternalAccountingLoss`, `CollectorDisabled { name }`. Deliberately
excluded: cache-format mismatch and discovery-backend degradation — those
trigger cold rebuilds and full scans, which are slow, not unsound. A
candidate global kind must show an unsoundness path to join.

Every variant has a producer that exists today or in an approved spec —
no speculative variants.

### A deliberate looseness, named

Nothing type-level stops a collector from minting a graph- or query-phase
variant through the facade. Phase-split reason enums would triple the type
surface to prevent a failure that is already loud: a spurious deopt
over-selects, appears in the report, and deviates the `check_repo`
baselines (SF-9). Review and baselines own this.

### Extension process (DT-6)

The enum is the single source of truth:

1. `DeoptReason::all_tags()` (exhaustiveness pinned by a unit test) feeds
   `cargo xtask check-arch`. A variant with a payload-dependent tag
   (`UnhandledOpaqueConstruct`) enumerates every tag it can produce.
2. Tags are unique, kebab-case, and **append-only** against a checked-in
   snapshot — a tag is a stable identifier persisted in two cache formats;
   renaming one requires a store schema bump, and the snapshot check makes
   that deliberate.
3. Every value in `docs/validation/miss-tags.json` must be a member of the
   tag set or `"unclassified"`. Any `"unclassified"` **fails CI** until a
   variant lands (with producer + fixture/detector entry) or an explicit
   waiver row with rationale exists.

Adding a variant is one PR: variant + `tag()` arm (compiler-forced) + doc
comment naming the producer + its test. Migration note: the existing
shadow tag `missing-deopt` re-tags to `conservation-violation`
(SeedConservation — the unknown-changed-package class) on the shadow
branch; a one-line follow-up.

## Concurrency & persistence

**There is no concurrent ledger.** Fact phase: each rayon task owns its
file's `DeoptSink`, exactly like the per-file `Interner`/`DiagnosticBag`
pattern in `collection.rs`; the sink travels in the extraction payload;
the sequential merge phase folds sinks into the pipeline accounting that
`finalize` later consumes. Graph phase: sequential by construction. The
sealed spec's per-file binding invariant makes the file the natural shard;
the brief's "sharded-merge vs lock" fork dissolves.

**Persistence & warm path (G4/DT-7).** Persisted deopts serialize the FULL
`DeoptReason` including typed payloads — required by TN's scoped-taint
derivation and by per-site `detail` rendering on warm paths.
`DeoptEntry`-style projections (tag + location) are output-only, never a
storage format. **Schema ownership:** DT's plan owns the complete
`CachedFileFact` schema change (fact-phase deopts with full payloads);
graph-phase deopt persistence is owned by SF's `GraphCacheFile` change
(decision 8). VT adds manifest fields only. A cache hit replays them
inside the rayon task exactly where `from_cached_concurrent` replays
interned facts, so **cold ≡ warm is a property of the payload, not a
replay mechanism**.

**Retraction stays exact.** A delta file's re-extraction produces a fresh
sink that replaces the file's entry; `apply_batch` discharges the old
entry's tokens via `DeoptSink::retract_file` before dropping. `refine()`
retracts by minting `ResolutionSucceeded` first — accounted, then
discharged.

## Failure containment

Analysis sites cannot leak tokens — recording precedes the receipt. The
remaining hazard is soll's own plumbing losing a *recorded* deopt between
sink and seal. **The bomb's habitat:** an undischarged `Deopt` exists when
a `DeoptSink` is dropped without being folded — error/early-return paths
in the merge plumbing, or a forgotten payload channel. Legal discharge =
folded into the seal ∨ retracted (`retract_file`, `refine`). `Deopt::drop`
guards it:

**Legal discharges** (flag set before drop): folded into the sealed map by
`finalize`/`apply_batch`; serialized to cache; retracted via
`retract_file` or `refine()`.

**Debug/CI:** undischarged drop panics with reason + scope + invariant
text, guarded by `std::thread::panicking()`. Fires in every test run;
rayon worker panics propagate under nextest.

**Release — the airbag:** crashing and silence are both unacceptable, so:

```rust
static LOST_DEOPTS: AtomicU64 = AtomicU64::new(0);
static LOST_DETAILS: Mutex<Vec<LostDeoptInfo>> = …; // capped at 8 entries

// in Drop, release branch:
LOST_DEOPTS.fetch_add(1, Ordering::Relaxed);
lost_details_push_capped(self.details());   // locked only on this bug path
eprintln!("soll: internal error: soundness accounting lost ({reason}, {scope}) \
           — this is a soll bug, please report it. Selection will be widened.");
```

The seal drains the counter via `swap(0, Ordering::SeqCst)`; additionally,
the output-write path re-checks the counter once before serializing (last
chance). **Happens-before argument:** single-shot CLI is race-free because
the seal runs after all rayon tasks join. Watch mode worst case is a loss
surfacing one batch late — documented explicitly. At seal, a nonzero
counter delta mints `GlobalDeoptKind::InternalAccountingLoss`, with the
drained detail buffer embedded in the report entry:

```json
{ "reason": "internal-accounting-loss", "scope": "global", "count": 1,
  "lost": [ { "reason": "unhandled-dynamic-import", "file": "src/routes/lazy.tsx" } ],
  "lostTruncated": false }
```

→ ⊤ taint → conservative selection → `expanded: true` (mode stays `sound`).
The detail buffer matters because stderr is best-effort by construction:
nextest-soll and the napi/jni adapters consume stdout JSON, and JNI hosts
have no meaningful process stderr — the report entry is the only artifact
guaranteed to survive, so the bug report must write itself there. No
logging dependency is introduced; `eprintln!` is the codebase-native
channel.

The counter is process-global by design: a loss anywhere degrades every
concurrent seal (watch mode) — over-selection, the safe direction. Tests
serialize via the counter-delta protocol (`swap(0)` at seal).

## DiagnosticBag: separate concerns, derived rendering

The soundness-overlapping `ErrorCode` variants — `ParseError`,
`OversizedFile`, `UnresolvedImport`, `MalformedTsconfig`,
`MalformedPackageJson` — **stop being emitted at analysis sites and are
deleted from `ErrorCode`**. Those events are deopts now. User-visible
soundness output derives from the **sealed** deopt map at output time,
which buys:

- **Retraction correctness for free:** a refined import can never show a
  stale warning — rendering from the sealed map is post-retraction by
  construction.
- **Cold ≡ warm UX for free:** replayed deopts render identically across
  cache states. (Today's warm runs silently lose analysis-time
  diagnostics; this fixes that as a side effect.)

`DiagnosticBag` survives, slimmed to what it is good at: non-soundness,
render-only notices (`ProvisionAvailable`, `StarExportInBarrel`,
`CycleDetected`, IO/discovery errors). The removal of the overlapping
variants is a breaking change to the diagnostics JSON array; it rides
SF's already-approved `Sealed<T>` output-contract break.

## Report shape

Inside SF's `SoundnessReport.deopts`, grouped by tag:

```json
{
  "reason": "unhandled-dynamic-import",
  "count": 3,
  "sites": [
    { "file": "src/routes/lazy.tsx", "line": 42, "column": 17,
      "span": { "start": 1204, "end": 1239 } },
    { "file": "src/admin/panel.tsx", "line": 9, "column": 30,
      "span": { "start": 301, "end": 322 } }
  ],
  "sitesTruncated": false
}
```

- `count` is always exact; `sites` is capped at 50 per reason
  (`sitesTruncated` flags overflow).
- Site-specific payloads (`UnresolvedSpecifier.specifier`) render as
  `detail` per site; grouping payloads (`UnparseableConfig.kind`,
  `UnhandledOpaqueConstruct.construct`) split into separate summary
  entries via their tag.
- Human rendering: `diagnose` and the expanded-selection footer print `tag (count)`
  + `file:line:col` lists — the top-node brief's "make your code
  analyzable" feedback loop with exact coordinates.

## Enforcement

Rule IDs stable for the aggregate traceability matrix; superseded rules
marked, not renumbered.

| ID | Rule | Enforcement |
|----|------|-------------|
| DT-1 | `Deopt` crate-private; `DeoptSink::deopt` sole public write; `DeoptReceipt` mintable only by sinks (private field, no `Clone`/`Copy`) | Rungs 1–2; rung 3 trybuild: `construct_receipt_directly.rs`, `name_deopt_type.rs`; rung 4 API snapshot (no reader type exported) |
| DT-2 | Bails cannot be silently unrecorded where a bail-shaped value exists: `add_unresolved_edge` requires a receipt; `Coverage::Partial` will (VT) | Rung 2 signatures; rung 3 trybuild: `unresolved_edge_without_receipt.rs`; workspace `unused_must_use` deny |
| DT-3 | Internal bomb fires on undischarged drop (debug/test); retraction paths are legal discharges | Rung 7 `catch_unwind` unit tests, incl. a retraction-is-legal case |
| DT-4 | Release: airbag records loss (counter + detail buffer) → `internal-accounting-loss` → `expanded: true`, never silence | Rung 7 in the `--release` CI lane (aggregate lane 1) |
| DT-5 | *Superseded by SF-1* — report constructibility is the seal's rule | — |
| DT-6 | Enum-canonical tag inventory: unique, kebab-case, append-only vs snapshot; shadow tags ⊆ tags ∪ `{unclassified}`; `unclassified` fails CI | Rung 8 `check-arch` |
| DT-7 | Fact-phase deopts round-trip `CachedFileFact`; cold ≡ warm deopt maps | Rung 7 property test (`crates/integration-tests`, crosses `store`) |
| DT-8 | Every obligation discharged exactly once: claimed or auto-deopted; the reconciler is the sole exit and no API drops an `ObligationSet` | Rungs 1–2 (module privacy); rung 7 totality property test |
| DT-9 | Detector non-vacuity: per construct class per language, a fixture asserts detection + auto-deopt with location | Rung 7 fixtures |
| DT-10 | New construct classes pass the over-selection budget (measured deopt density on the `check_repo` corpus, recorded in the PR) | Rung 8 — rides SF-9's baselines (a density explosion is a baseline deviation) |

## Testing strategy

Beyond the table:

- **Unit:** `tag()` exhaustiveness/uniqueness/kebab-case;
  `SourceLocation` resolution incl. multibyte lines; airbag detail-buffer
  cap; counter-delta protocol.
- **Property:** reconciliation claim-matching is span-exact under random
  record/obligation sets (no obligation double-discharged, none dropped);
  sink merge preserves counts across arbitrary rayon partitions.
- **Contract:** JSON shape of `deopts` summaries (`sites`,
  `sitesTruncated`, per-site `detail`).
- **Integration:** cold ≡ warm fact-phase deopt equivalence (DT-7);
  founding-example fixture — `React.lazy(() => import(expr))` with the
  collector's non-literal handling *removed* still yields
  `unhandled-dynamic-import` at the exact location.
- Watch-mode retraction exactness is SF's watch-equivalence property;
  this design adds the fact-phase half via DT-7.

## Migration order

Each step verifiable alone:

1. `crates/soundness` — types, tags, airbag, `check-arch` inventory
   check (DT-6).
2. Sink plumbing: `&mut CollectorContext` signature change + per-file
   sinks through the `collection.rs` merge (mechanical, ~20 collectors).
3. Obligations module + reconciler + detector fixtures (DT-8/9); the
   founding-example fixture goes green.
4. Graph phase: `add_unresolved_edge(receipt)` + `UnresolvedSpecifier`
   mint at the central arm (DT-2).
5. `CachedFileFact` schema bump + warm replay (DT-7) — coordinate to ride
   VT's verdict bump as one schema change if both land near-term.
6. `ErrorCode` slimming + derived rendering — rides SF's `Sealed<T>`
   output work.
7. `--release` lane airbag test; shadow-branch re-tag of `missing-deopt`.

**Dependencies, stated:** the read side (drain/mode/retraction
bookkeeping) is SF's `finalize/` — steps 4–6 land against it. VT consumes
`DeoptReceipt` when it lands; nothing here waits on VT except the shared
schema-bump opportunity in step 5.

## Known limits (explicit)

- **Construct classes not yet in the detector list** (e.g.
  `new Worker(url)`) remain invisible until shadow validation surfaces
  them. The remediation is one central detector addition, protected
  forever after — the gap does not vanish; it stops being distributed
  across every collector.
- **Lying `Complete` verdicts** are VT's problem (oracles, shadow
  validation), not this design's: types make silence unrepresentable
  where a bail-shaped value exists, obligations make every *known* opaque
  class safe-by-default, and shadow validation converts unknown classes
  into known ones. A never-yet-discovered bail class before shadow
  validation catches it is irreducible by any static mechanism.
- **Reason quality is unenforceable by types.** A site can discharge with
  a lazy or wrong `DeoptReason`; the feedback loop is shadow-validation
  miss-tagging against the taxonomy (DT-6).
- **FFI:** receipts and sinks do not cross napi/jni; adapters get the
  report (SF's `Sealed<T>` + G7 contract tests), not the mechanism.

## Interactions with sibling briefs

- **Sealed finalization (SF):** this design produces what the seal
  consumes — per-file sinks folded into `PipelineFinalizer`'s accounting.
  `DeoptScope`, retraction semantics, and graph-cache persistence are
  SF's decisions, honored unchanged. Obligations are "identity 0,"
  entirely pre-seal.
- **Verdict types (VT):** `Coverage::Partial` will demand a
  `DeoptReceipt`, welding "claims partial" to "recorded why."
  `MacroGeneratedCode` deopts are the payload of macro-related `Partial`
  verdicts. Shared store-schema bump opportunity in migration step 5.
- **Top node (TN):** `GlobalDeoptKind` is one shared taxonomy with the
  scoped-⊤ registry (TN-4). Deopt density with exact locations feeds the
  ⊤-density measurement plan (G8) and the analyzability feedback loop.
- **Aggregate:** G4 (rayon/warm path) closed by decisions 2 + the
  `CachedFileFact` persistence; the release lane (DT-4) is aggregate CI
  lane 1; the T5 inventory's "non-goal with a deopt, never silence" rule
  is implemented by `KnownUnsupported`.
