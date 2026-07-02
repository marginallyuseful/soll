# Brief — Aggregate Guarantees & Interplay Gaps (Soundness by Construction)

> Brainstorming input for the **cross-measure review**. Run this after the
> per-measure brainstorms, before planning. The per-measure briefs:
>
> 1. [soundness-polarity-reducers.md](soundness-polarity-reducers.md) — additive/pruning capability split
> 2. [soundness-verdict-types.md](soundness-verdict-types.md) — `Coverage` closed-world verdicts
> 3. [soundness-deopt-tokens.md](soundness-deopt-tokens.md) — drop-bomb tokens + ledger
> 4. [soundness-sealed-finalization.md](soundness-sealed-finalization.md) — sealed outputs + conservation identities
> 5. [soundness-top-node.md](soundness-top-node.md) — ⊤ node, deopts with teeth
> 6. [soundness-oracles-config-polarity.md](soundness-oracles-config-polarity.md) — runner oracles + config polarity
>
> Empirical counterpart: [soundness-shadow-validation.md](soundness-shadow-validation.md).

## Why this exists

Each measure closes a class of silent underselection. None is sufficient alone,
and several interact — sometimes constructively (tokens feed identities feed
⊤), sometimes hazardously (pruning vs. ⊤ taint, verdicts vs. cache). This brief
exists to (a) state precisely what guarantee the *sum* buys, (b) enumerate the
interplay gaps that no single-measure brainstorm will surface, and (c) keep the
trusted base explicit and small.

## The guarantee, stated precisely

Today, a missed test can be caused by a bug *anywhere* in the pipeline, and
nothing distinguishes "analyzed and safe to skip" from "never looked."

With all measures landed, the claim becomes:

> **For any change set, if soll's selection misses a truly-affected test, the
> cause lies in a finite, enumerated trusted base — and in no other place.**

The trusted base:

| # | Component | Why it stays trusted | Containment |
|---|-----------|---------------------|-------------|
| T1 | Residue detectors (per language) | Over-approximators; a detector miss hides an extraction miss | Kept grep-dumb; fuzzed in isolation; oxc-differential in CI |
| T2 | `Complete` verdicts from collectors | Claims, checkable only by oracles | Oracle fixtures; shadow-validation miss tagging |
| T3 | `PruningReducer` justifications | The only code allowed to shrink selection | Enumerable (`grep impl PruningReducer`); shadow/audit mode; property tests |
| T4 | Affected-set BFS + finalize + ledger core | The mechanism itself | Small, stable, property-tested (monotonicity, self-inclusion, cold/warm equivalence) |
| T5 | Edges without syntax | No syntactic anchor to conserve | Inventoried below; each item covered or explicitly non-goal |
| T6 | Explicit user waivers (`unsound = true`) | Deliberate opt-out | Stamped in every `SoundnessReport` |
| T7 | Oracle fixture coverage | Sampled, not proven | Adversarial fixture design per runner pattern-class |
| T8 | Store/cache deserialization (warm path) | Cached facts bypass extraction | Conservation identities checked on warm path too; cold/warm equivalence property |

Everything outside this table is covered **by construction**: additive reducers
cannot remove, unaccounted records/seeds cannot survive finalize, recognized
bails cannot be forgotten (drop bombs), recorded deopts cannot fail to expand
selection (⊤).

Corollary — **every shadow-validation miss becomes diagnosable**: it must map
to exactly one of T1–T8. If a miss maps to none, the architecture itself is
wrong, which is the strongest possible finding. This transforms shadow
validation from "measure the miss count" into "attribute every miss to a
trusted-base row," and each row has a predefined remediation channel.

## The claim ladder (per phase)

| Phase | Lands | Supportable claim |
|-------|-------|-------------------|
| P1 | Verdicts + ledger + sealed finalize + report in output contract | "Every *recognized* analysis bail is recorded and visible in every output." |
| P2 | Seed conservation + record conservation + residue detector + ⊤ | "Every changed path and every syntactic import is accounted for; deletions and dynamic imports select conservatively." |
| P3 | Additive/pruning trait split + shadow audits | "The underselection surface is an enumerable list of pruning passes, each with machine-checkable justifications." |
| P4 | Oracles + config polarity defaults | "Test classification is checked against the runner itself; defaults are sound; every departure from soundness is an explicit, stamped waiver." |

Marketing honesty note: "never underselects" remains conditional on T1–T8 even
at P4. The defensible headline is: *"underselection cannot happen silently —
every conservative expansion and every waiver is visible in the output."*
Shadow validation then tests the residual empirically.

## Interplay gaps

These are cross-measure hazards that individual brainstorms will miss. Each
needs an owner-decision during the aggregate review.

### G1. ⊤ taint × pruning justifications (correctness-critical)

Barrel symbol-filtering prunes importers whose symbols don't trace to the
change. A ⊤-tainted file's effects can't be symbol-traced — *its symbol set is
unknowable*. **Rule to enforce: no prune may sever a path from a ⊤-tainted
node to a test.** Where is this enforced — inside each `PruningReducer`
(trust), in the `Prune` applier (checked), or as a finalize-time invariant
(verified)? Recommendation to pressure-test: the applier rejects prunes on
taint-carrying paths, and finalize asserts reachability preservation on a
sample.

### G2. Verdicts × cache versioning (correctness-critical)

`Coverage::Complete` is relative to the analyzer: a fact cached as Complete
under collector-set v1 is a **lie** under v2 (new collector extracts more).
Cache keys must fingerprint parser version + collector-set + relevant config.
This interacts with pack-based CI seeding (packs built by older soll versions)
and with `CacheScope::Global` reducer caching. Decide the fingerprint
composition once, in one place — not per-consumer.

### G3. Seed conservation × deletion mechanism × cold/warm equivalence

Identity 2 forces deleted files to be classified; the chosen handler
(previous-graph consult vs. reverse specifier resolution vs. conservative
select-all-ex-dependents) determines whether cold and warm runs agree. Today
they likely diverge (warm cached edges still reference the old resolved
FileId; cold builds can't). **Cold/warm equivalence must become a
finalize-checked property**, not a hope — otherwise G3 silently reopens per
cache state.

### G4. Drop bombs × rayon × warm path

Ledger must be concurrent (facts extraction is batch-parallel), drop bombs
must guard `std::thread::panicking()`, and — easy to miss — **the warm path
never runs extraction**, so deopts must be persisted in `CachedFileFact` and
replayed into the ledger on cache hit, or warm runs lose their deopts and
under-taint relative to cold runs (a G3-shaped divergence via a different
door).

### G5. Refinement × additive contexts

Replacing an `Unresolved` placeholder edge with a `Resolved` edge is
remove+add and *narrows* would-be ⊤ taint — refinement is semantically a
prune. Rule to pressure-test: refinement is only legal when it **discharges a
deopt through the ledger** (justification: "resolution succeeded"), making the
narrowing accounted rather than silent.

### G6. Annotations as pruning side-channel

The `BARREL` annotation (written by an enrichment reducer) gates the pruning
BFS. Capability-splitting reducer *code* doesn't help if reducer *data* can
flip pruning behavior. Options: polarity-declared annotation keys; or pruning
passes may only read annotations written by declared-pruning-relevant writers,
checked at pipeline composition time.

### G7. Report propagation across the FFI

Rust types force the `SoundnessReport` to exist, but a JS/Kotlin adapter can
ignore it and present a pruned selection as clean. Mitigation: the report
carries `mode: sound | degraded | waived`, and **adapter CI includes a
contract test** asserting the adapter echoes the mode into its own output
(e.g. the jest adapter prints the waiver banner). This is convention at the
FFI edge — the one place the pit of success can't be typed. Name it, test it.

### G8. ⊤ density × the headline pruning number

⊤ makes messy repos honestly expensive: selection approaches "run everything."
This collides with the shadow-validation brief's honesty number (b) — median
pruning on messy repos. The shadow harness should therefore measure pruning
**with and without** ⊤/deopt teeth to attribute the cost, and that data feeds
the scoped-⊤ design (directory/package-scoped tops recover value where a
soundness argument exists). Decide the measurement plan before P2 lands, or
the honesty number and the soundness number will be conflated in the results.

### G9. Conservation × watch mode and `inspect`

Watch mode applies incremental batches; `cli_inspect` builds scoped views. Do
they re-run finalize per batch (cost?) and does `inspect` get a scoped
finalizer or bypass (backdoor?)? Every output path must cross *a* finalizer or
the seal is decorative.

### G10. Phase sequencing dependencies

P2's ⊤ requires P1's verdicts/ledger. P3's shadow audits requires P1's report
plumbing. P4's polarity defaults can land independently but its waiver
stamping requires P1. The residue detector (P2) and oracles (P4) are the only
checks on T2-class lies from P1 — meaning **P1 alone can create false
confidence**: verdicts exist but nothing validates them. Ship P1+P2 together,
or explicitly message P1 as plumbing-only.

## Edges-without-syntax inventory (T5 residual)

Every item must end up either *covered by a mechanism* or *documented non-goal
with a deopt*:

| Construct | Status under the measures |
|-----------|--------------------------|
| `vite/playwright/postcss/tailwind` config effects | Covered: out-of-band config edges (additive provisions, default-on per polarity) |
| tsconfig changes | Covered: `TsconfigDepReducer` edges |
| Jest `moduleNameMapper` / vitest aliases | Covered: config collectors + alias reducers (verify coverage completeness in review) |
| `globalSetup` / setup files | Covered by out-of-band plan (pending — must land) |
| Ambient `.d.ts` declaration merging | **Uncovered.** No import syntax. Candidate: treat ambient-declaration files as ⊤-importers-of-them… direction unclear — needs a decision (deopt-per-ambient-file?) |
| Rust proc-macro-generated imports | Partially: `rust_macro_use` collector exists; residue detector cannot see generated code → verdict-level `Partial` for macro-using files (decide threshold) |
| `include!` / `build.rs` outputs | Non-goal per concept doc — but must produce a *deopt*, not silence |
| Lockfile / dependency changes | Covered: `compute_with_deps` + lockfile diffing |
| `.env*` files | Explicitly deferred in out-of-band brief — must become a stamped non-goal deopt, not silence |

## Open questions for the aggregate review

1. Sign off the trusted-base table: is anything missing? Is each containment
   strategy funded (fuzzing, fixtures, property tests are all work)?
2. Resolve G1 enforcement locus and G2 fingerprint composition — both are
   single-point decisions that many plans will depend on.
3. Decide the G8 measurement plan and its ordering relative to shadow
   validation (run shadow validation *before* the measures land to get a
   baseline miss corpus? That would also produce the miss-tag taxonomy for
   `DeoptReason` for free).
4. Confirm the claim ladder wording per phase with whoever owns external
   messaging — the difference between "never underselects" and "never
   *silently* underselects" is the entire product promise.
5. Which phases ride together (G10): proposal P1+P2 as one plan, P3 and P4 as
   independent follow-ups.

## Success criteria for this review

- Every interplay gap G1–G10 has a written decision or a named owner.
- The trusted base fits on one page and every row has a containment mechanism
  in some plan's scope.
- The edges-without-syntax inventory has no row marked "silence."
