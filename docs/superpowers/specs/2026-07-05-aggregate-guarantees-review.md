# Review — Aggregate Guarantees: Cross-Measure Reconciliation

> The cross-measure review mandated by
> [soundness-aggregate-guarantees.md](../../briefs/soundness-aggregate-guarantees.md),
> conducted against all six approved per-measure designs:
> [SF](2026-07-02-sealed-finalization-design.md) ·
> [DT](2026-07-02-deopt-tokens-design.md) ·
> [VT](2026-07-05-verdict-types-design.md) ·
> [TN](2026-07-05-top-node-design.md) ·
> [PR](2026-07-05-polarity-reducers-design.md) ·
> [OC](2026-07-05-oracles-config-polarity-design.md).
>
> This is a reconciliation document, not a new design: it records where
> the specs settled the brief's open items, where they *changed* the
> brief's assumptions, and the residual actions that fall to planning.

## The guarantee, as actually built

The brief's claim survives with one strengthening (OC's invariant):

> For any change set, if soll's selection misses a truly-affected test,
> the cause lies in a finite, enumerated trusted base — and **the output
> was never silently unsound**: every conservative expansion is visible
> (`expanded` + detail blocks), and `unsound` is reachable only through
> visible configuration, never through soll internals.

The mode model changed underneath the brief: SF's binary
`sound | degraded` became OC's two-axis `mode: sound | unsound` ×
`expanded: bool`. G7's original wording (`sound | degraded | waived`) is
superseded; there is no waiver machinery at all. All six specs now carry
applied revision sections (2026-07-05). The final mode model
(`sound|unsound` × `expanded`) is built from SF's plan onward—`degraded`
never ships. OC's remaining mode work is wiring `ProvisionAudit` into the
dormant `unsound` derivation. SF property 5 relocated verbatim to
`expanded`; DT decision 3 and TN decision 8 re-pointed.

## Interplay gaps G1–G10: dispositions

| Gap | Disposition | Where |
|-----|-------------|-------|
| G1 ⊤ × pruning | **Closed, structurally + checked.** BFS half: taint seeds enter as `BarrelUnconditional` — no code path can symbol-filter them (TN decision 6). Reducer half: `apply_prunes` consults `TaintSet::is_tainted` and discards+counts (PR); vacuous until the first pruner, by design | TN §BFS, PR §applier |
| G2 verdicts × cache | **Closed.** Both caches (`CachedFileFact`, `GraphCacheFile`) persist full `DeoptReason` payloads (resolution A1); `DeoptEntry` is output-only; TN's warm-path scoped taint is thereby guaranteed. Per-analyzer `VERSION` consts (each parser/collector); CI holds per-analyzer source-hash snapshots: source change ⇒ PR must bump `VERSION` (invalidates) or re-bless the snapshot (recorded waiver, T10-style). Warm validity is per-file: hit valid iff the file's routed analyzer set + versions match what the fact recorded. Upgrades stay warm except files whose analyzers actually changed (resolution C-ii-b). **Residual, flagged to planning:** persistent *reducer resolution* caches (`CacheScope::Global`), if any survive on disk, must key under the same fingerprint — audit in VT migration step 3 | VT §fingerprint |
| G3 deletion × cold/warm | **Closed at the classification level.** Seeds classify totally (SF identity 2); deletion precision is the named `DeletionHandler` sub-spec with a conservative default; cold ≡ warm is property 1, extended by VT (verdicts) and TN (taint) | SF §identity 2 |
| G4 bombs × rayon × warm | **Closed, dissolved rather than solved.** No concurrent ledger exists (per-file sinks, sequential merge — DT decision 2); receipts replaced tokens so no bomb crosses threads (DT decision 1); warm replay rides `CachedFileFact` (DT-7). Receipts are decision 1, persistence via decision 7 | DT decisions 1 + 2 + 3 + 7 |
| G5 refinement | **Closed.** `refine(record_id, edge)` is a sealed atomic operation that discharges `ResolutionSucceeded` — narrowing is accounted, never silent (SF decision 11); PR confirms no reducer-level path exists | SF §decision 11, PR §non-goals |
| G6 annotation side-channel | **Closed at the honest level.** `PruneGating` keys + `PruneGateWrite` capability + inventory + duplicate-name scan (PR decision 6). Stated limits: internal mint fence is rung 6; polarity *declarations* are review-trusted with a grep heuristic | PR §annotation polarity |
| G7 FFI propagation | **Closed at the honest floor.** Adapters echo `mode` + `unsoundCauses` (contract test per package, OC-5); JS packages expose `onUnsound` policy. Downstream *obedience* remains unenforceable — named residual | OC §consumer surfaces |
| G8 ⊤ density × headline | **Decided.** Shadow harness measures selection with/without taint firing (TN migration step 6); `check-repo` baselines pin per-repo `mode`/`expanded` (SF-9 + OC); the scoped-⊤ registry (N1/N2 shipped) is the recovery lever, extended only by argued narrowings | TN §testing, OC §baselines |
| G9 watch/inspect × seal | **Closed.** All output paths cross the seal (SF-2); `apply_batch` re-seals with exact retraction (property 2, extended to taint by TN); `inspect` uses `mint_report` — no bypass | SF §architecture |
| G10 sequencing | **Decided — see § Plan sequencing** | below |

## Trusted base, revised

The specs shrank some rows and reshaped others. Revised table (supersedes
the brief's):

| # | Component | Change from brief | Containment |
|---|-----------|-------------------|-------------|
| T1 | Parser/extraction correctness | **Reshaped.** Runtime residue detectors are gone (SF descope); the trusted claim moved offline | CI fuzz/oxc-differential lanes (owned by shadow-validation effort); DT's obligation detectors cover the *known-construct* half at runtime |
| T2 | Analysis-site deopt discipline + obligation-detector inventory | **Shrunk.** Verdicts are derived, not declared (VT) — no declared-`Complete` to trust; the trusted surface is "sites call `ctx.deopt`" + "detectors enumerate every opaque-construct class" | DT obligations (unclaimed ⇒ auto-deopt); central detector modules; shadow miss-tagging |
| T3 | `PruningReducer` justifications | **Empty set day one** (PR decision 1). First future entry: symbol-tracking | Sealed trait + PR-8 inventory + PR-7 differential + taint discard |
| T4 | BFS + finalize + seal core | Unchanged | SF/TN/VT property suites (identities 1a/1b/2/4, cold≡warm≡watch, TN-1/2) |
| T5 | Edges without syntax | Inventory reconciled — § below | Per-row |
| T6 | Explicit provision disables | **Rewritten.** No waiver machinery; disables stamp `unsound` automatically, defaults included — "never silent" replaces "stamped waiver" | OC-3 stamp underivable outside the seal; `soll config --effective`; diagnose dead-disable detection |
| T7 | Oracle fixture coverage | **Systematized.** Pattern-class manifest per runner (OC-6) replaces "sampled, hope fixtures suffice" | xtask manifest ↔ class-list check; allowlisted divergences carry linked issues |
| T8 | Warm-path deserialization | Tightened | Per-analyzer `VERSION` consts + CI bump-or-bless source-hash snapshots (recorded waiver); per-file warm validity via recorded analyzer set + versions (VT-4); sealed-outcome round-trip (SF decision 8); payload-lossless deopt persistence is load-bearing for scoped taint (TN) and property-checked |
| T9 | The arch-test suite itself | Unchanged | Compiler rungs preferred; rung-6 rules minimized (4); arch diffs reviewed like production code |
| T10 | **New:** registered soundness arguments | Scope narrowings (TN-4), containment exceptions (OC-7), anchor claims (OC-8) — human-written arguments the machine checks the *existence and review* of, not the truth | Registries + argument docs + snapshot diffs; widening always legal |
| T11 | **New:** JS/FFI downstream behavior | Adapters can ignore the report after echoing it | OC-5 contract tests verify propagation; obedience is the consumer's responsibility, by design (down-the-stack policy) |

Every shadow-validation miss must map to exactly one of T1–T11; a miss
mapping to none is an architecture bug — that diagnostic discipline is
unchanged from the brief and now has sharper rows to land on.

## Edges-without-syntax inventory (T5), reconciled

| Construct | Status after the six specs |
|-----------|---------------------------|
| vite/playwright config effects | Covered: `AdditiveTool` provisions; off+anchor ⇒ `unsound` (OC) — the brief's "default-on per polarity" changed to "default-off, never silent" |
| tsconfig changes | Covered: `TsconfigDepReducer` (AdditiveCore, anchored) |
| Jest `moduleNameMapper` / vitest aliases | Covered: config collectors; completeness lands under the OC-4 classification-oracle lane |
| `globalSetup` / setup files | **Pending — named dependency, the inventory's one debt row.** The out-of-band-config plan must land; until then setup-file changes classify as seeds visibly but under-connect. Owner: out-of-band plan |
| Ambient `.d.ts` declaration merging | **Baseline already covered by DT:** `KnownUnsupported { AmbientDeclarationMerge }` deopts → `Partial` (VT) → taint (TN) — never silence. **Precision decision recorded here:** `declare module "x"` *has* syntax, so a future collector can add conservative edges (importers-of-`x` → the augmenting `.d.ts`) and discharge the deopt — a new plan-scope item, not a soundness gap |
| Rust proc-macro imports | Covered: `rust_macro_use` collector + `MacroGeneratedCode` deopts → `Partial` (VT) → `Global` taint (TN). The brief's "decide threshold" resolves to: unresolvable macro-provided imports deopt; resolvable ones are edges |
| `include!` / `build.rs` outputs | Covered as stamped non-goal: `KnownUnsupported` deopt (DT), never silence |
| Lockfile / dependency changes | Covered: `compute_with_deps` + TN-5 (external changes fire `Global` taint — the shadow corpus' one miss class, structurally closed) |
| `.env*` files | **Covered as stamped non-goal by DT:** `KnownUnsupported { EnvFile }` deopts — never silence. Residual precision question (should `.env` changes select consumers of runtime config?) belongs to the out-of-band plan; the review notes that a changed `.env` additionally classifies visibly in seed accounting (`Node`→`Inert` leaf under default discovery) |

No row is silent. Two rows (`setup files`, `.env*`) carry named owners
instead of mechanisms — they are the inventory's honest debt.

## Enforcement: rule-set drift and the matrix

Rules changed during design — the brief's matrix is stale. Deltas:

- **Dropped/superseded:** SF-5, SF-7 (identity 3 descoped), VT-5 (with
  it), DT-5 (superseded by SF-1 — report constructibility is the seal's
  rule).
- **Strengthened:** VT-1/VT-2 (no construction at all, vs. explicit
  choice); TN-2 (structural exemption, vs. checked rule); PR-2 (sealed
  trait, vs. grep).
- **Added:** VT-7 (routing totality + no-`Inert`-masquerade), PR-9
  (`replace_owned` containment), OC-7 (containment exceptions), OC-8
  (anchor arguments), TN identity 4 (verdict/taint balance).
- **Renamed in substance:** OC-3 (waiver stamping → unsound stamping).

**Decisions on the brief's open questions 7–8:** the traceability matrix
is *generated* — a script consolidates the `## Enforcement` tables from
the six design specs (single source of truth) into a checked-in artifact
that `cargo xtask check-arch` validates for completeness (every rule ID
→ ≥1 executable check; rung-6 rules carry their "why not rungs 1–3"
note; T10/T11-shaped rules carry explicit convention waivers). Fence
tests live in **one dev-only `crates/arch-tests`** (trybuild,
rust_arkitect, API snapshots), running under nextest and therefore under
`cargo xtask verify` unchanged.

**rust_arkitect due diligence stays open and blocks nothing early:** the
rung-6 rules (PR-3, PR-4, SF-2 belt, PR-5 caller pin) all arrive mid-
sequence. The due-diligence spike (fully-qualified paths,
macro-generated imports; grep backstop if it misses them) is a named
task inside the SF plan, before any rung-6 rule is claimed as enforced.

**CI lanes, costed and accepted:** (1) `--release` lane — DT-4's airbag
is untestable in debug; (2) fuzz/differential lane — owned by the
shadow-validation effort, hosts T1's offline containment and the
extraction-completeness oracle slot OC reserved; (3) oracle lane — OC-4,
per-PR fixtures hermetic via the pinned `packages/oracle-fixtures`,
nightly OSS. All three accepted.

## The claim ladder, as re-worded by the specs

| Phase | Lands | Supportable claim |
|-------|-------|-------------------|
| P1 | SF + DT | "Every recognized analysis bail is recorded, retracted exactly, and visible in every output — cold, warm, and watch" |
| P2 | VT + TN | "Every file carries a derived, cache-honest coverage verdict; every changed path and syntactic import is accounted; recorded deopts select conservatively (⊤), with scoped precision only under written argument" |
| P3 | PR | "The underselection surface is an enumerable list of pruning passes — currently the empty list — plus an inventoried set of capability-gated annotation keys" |
| P4 | OC | "Test classification is checked against the runner itself; provision defaults derive mechanically from declared polarity; soundness state is never silent — `unsound` is reachable only through visible configuration" |

The external headline (brief question 4): **"soll never underselects
silently"** — every conservative expansion is visible (`expanded`),
every configuration-induced risk is stamped (`unsound`), and the
residual is the one-page trusted base above. "Never underselects,
period" remains unclaimable at any phase; the difference is the product
promise and the marketing line must respect it.

**G10 / P1-false-confidence:** the brief's worry ("verdicts exist but
nothing validates them") softened structurally — verdicts are now
*derived from evidence* rather than declared claims, so P1+P2 no longer
manufacture unvalidated assertions. The remaining validation debt
(oracle lanes, P4) is about runner semantics, not about the verdict
mechanism. P1 still ships as "plumbing + visibility," messaged as such.

## Plan sequencing (G10 decision)

Dependency-ordered, one plan per spec, with early independent slices:

```
0. OC step 1 (vitest DEFAULT_INCLUDE fix + founding fixture) — ships immediately; a live bug
1. SF   — seal, identities, ChangeSet, refine door, report plumbing (+ rust_arkitect spike)
           Owns complete GraphCacheFile schema change: sealed outcomes + full-payload deopt map + per-node AnalysisOrigin bit
2. DT   — soundness crate, sinks, obligations, taxonomy, airbag        (needs SF interfaces)
           Owns complete CachedFileFact schema change: full-payload deopts + recorded analyzer set/versions
3. VT   — coverage derivation, Inert, analyzer fingerprint             (needs DT sinks; coordinates with DT on CachedFileFact bump, adds manifest fields)
4. TN   — taint set, scope registry, BFS teeth, density measurement    (needs VT + SF)
5. PR   — additive contexts, sealed pruning, annotation polarity       (strictly after DT completes: ReducerContext → AdditiveCtx rename, resolution D1)
6. OC   — provision classes, oracles, G7 contracts                     (needs all prior)
```

One sequencing note: the final mode model (`sound|unsound` × `expanded`) is
implemented in SF's plan from day one (resolution B1). No cross-plan rename
exists. OC step 3 shrinks accordingly (wiring `ProvisionAudit` into the dormant
`unsound` derivation).

## Success criteria: checked

- ✅ G1–G10: written decision each (table above); two carry residual
  actions with named homes (G2 reducer-cache audit → VT plan; G8
  measurement → TN plan).
- ✅ Trusted base: one page, 11 rows, every row a containment mechanism
  or a named owner (T5's one debt row: setup files, pending the
  out-of-band plan).
- ✅ Edges-without-syntax: no row marked silence; every row has a deopt
  or an edge mechanism; one row (setup files) carries a named pending
  plan.
- ✅ Rule IDs: matrix regenerates from spec enforcement tables;
  completeness checked by `check-arch`; rung-6 rules justified;
  convention-shaped rules (OC-5, TN-4, + PR-5's internal fence, OC-8)
  carry explicit waivers as T10/T11.
- ✅ CI lanes: three, costed, accepted; fuzz lane ownership assigned to
  the shadow-validation effort.

## What changed relative to the aggregate brief (summary for readers)

1. No waivers, anywhere — replaced by the two-axis mode and automatic
   stamping (OC settles SF's scheduled debate).
2. No runtime residue detector — T1 moved offline (SF), and VT's
   verdicts became derived rather than declared, shrinking T2.
3. ⊤ is a taint set, not a node — same semantics, no invariant
   pollution (TN).
4. The pruning surface starts empty — `PruningReducer` ships sealed with
   zero impls (PR).
5. Defaults did not flip — additive tool provisions stay opt-in but can
   never be silently off where they matter (OC).
6. The trusted base grew two honest rows (T10 registered arguments, T11
   FFI downstream) and shrank two (T2, T3).

## Post-review resolutions (2026-07-05)

Seven adversarial reviews (SF, DT, VT, TN, PR, OC, Aggregate) surfaced 15
blockers and 34 majors. All resolved via:

- **Forks:** A1 (full-payload persistence), B1 (final mode model from SF day
  one), C-i (two owned schema bumps), C-ii-b (granular cache invalidation), D1
  (hard PR-after-DT ordering), J1-a (two deliberate default flips, named).
- **Cluster fixes:** E1–E7 (SF), F1–F7 (DT), G1–G4 (VT), H1–H3 (TN), I1–I5
  (PR), J2–J6 + AG5 (OC/Aggregate).

Minors and nits (34 total) deferred to planning triage. Authoritative
decisions recorded in
[`docs/superpowers/reviews/2026-07-05-resolutions.md`](../reviews/2026-07-05-resolutions.md).
Spec revisions applied in the same change.
