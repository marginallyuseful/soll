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
| T9 | The arch-test suite itself (trybuild expectations, rust_arkitect parsing fidelity, API snapshots) | It guards the fences; nothing guards it | Prefer compiler rungs 1–3 where the trusted base is rustc; keep rung-6 rules minimal; arch-test diffs reviewed like production code |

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

Marketing honesty note: "never underselects" remains conditional on T1–T9 even
at P4. The defensible headline is: *"underselection cannot happen silently —
every conservative expansion and every waiver is visible in the output."*
Shadow validation then tests the residual empirically.

## Enforcement architecture

The measures define rules; this section defines how each rule *stays* true.
Organizing principle: **every architectural rule must name its enforcement
layer — a rule without an executable check is a convention**, which is the
failure mode this whole family exists to escape. Each measure brief carries an
`## Enforcement` table with rule IDs (PR-\*, VT-\*, DT-\*, SF-\*, TN-\*,
OC-\*) referencing the ladder below.

### The enforcement ladder

Push every rule to the highest rung it can reach; lower rungs are nets for
what upper rungs cannot express.

| Rung | Mechanism | Enforces | Failure mode |
|------|-----------|----------|--------------|
| 1 | Cargo crate topology | Cross-crate dependency rules (e.g. only `soll-soundness` holds ledger internals) | Doesn't compile |
| 2 | Visibility, sealed traits, capability tokens, `#[must_use]`, required trait methods | Who can construct / implement / mutate / ignore what | Doesn't compile |
| 3 | Compile-fail tests (`trybuild`) | That rungs 1–2 *stay* true: anti-patterns asserted not to compile | Test failure on fence erosion |
| 4 | Public-API snapshot (`cargo-public-api` or similar) | No accidental `pub` widening of soundness-critical types | Test failure |
| 5 | Lints (`clippy.toml` `disallowed-methods`/`disallowed-types`; dylint if per-module rules are ever needed) | Global "nobody calls X" rules | Clippy `-D warnings` (already wired workspace-wide) |
| 6 | rust_arkitect | Intra-crate module dependency rules Cargo cannot see | Test failure |
| 7 | Runtime invariants + property tests | Conservation identities, ⊤ semantics, lattice laws, cold≡warm equivalence | Test failure |
| 8 | xtask conformance checks + CI lanes | Inventories, allowlists, mapping tables, oracles, fuzzing, FFI contracts | CI failure |

Rungs 1–3 are the preferred home: the compiler is already maximally trusted,
and trybuild turns type-level claims into regression tests. Today a
`pub(crate) → pub` widening on a soundness-critical constructor breaks zero
tests; with rung 3 it is a red build. Rung 3 is therefore not optional
polish — it is the *test suite for the pit of success itself*.

### Where it lives

- **`crates/arch-tests`** (dev-only crate): trybuild compile-fail cases,
  rust_arkitect rules, public-API snapshots. Runs under nextest, so it is
  automatically part of `cargo xtask verify` — no new developer workflow.
- **`cargo xtask check-arch`** (rung 8): impl-inventory snapshots (PR-8), the
  `#[cfg(test)]`-backdoor allowlist (SF-4), the `DeoptReason`↔miss-tag mapping
  (DT-6), the scoped-⊤ registry (TN-4), fixture-manifest coverage (OC-6), and
  traceability-matrix completeness (below). Precedent: `check-plans`,
  `check-agent-parity`.
- **Three new CI lanes**, costed here rather than hidden inside plans:
  1. a `--release` test lane — DT-4's release-mode drop behavior is
     untestable in debug lanes;
  2. a fuzz lane — SF-7 detector fuzzing and the lexer↔oxc differential;
  3. an oracle lane — OC-4 spawns real runners (vitest/jest) over fixtures
     and pinned OSS repos on a pinned runner-version matrix.

### Traceability matrix

The consolidated matrix is a checked-in artifact validated by `check-arch`
for completeness: every rule ID maps to at least one executable check; a rule
that bottoms out at "convention + review" must carry an explicit waiver with
rationale. Distribution by rung:

| Rung | Rules |
|------|-------|
| 1–2 (compiler) | PR-1 PR-2 PR-5 PR-6 VT-1 VT-2 DT-1 DT-2 DT-5 SF-1 SF-2 TN-2 OC-1 OC-2 |
| 3 (trybuild) | PR-1 PR-2 VT-1 DT-1 SF-1 |
| 4 (API snapshot) | VT-2 DT-5 SF-1 |
| 6 (rust_arkitect) | PR-3 PR-4 SF-2 SF-5 |
| 7 (runtime/property) | PR-6 PR-7 VT-3 VT-4 VT-5 DT-3 DT-4 DT-7 SF-3 SF-6 TN-1 TN-2 TN-3 TN-5 OC-2 OC-3 |
| 8 (xtask/CI) | PR-8 VT-4 VT-6 DT-6 SF-4 SF-6 SF-7 TN-4 OC-4 OC-5 OC-6 |

The shape is deliberate: correctness-critical rules cluster on rungs 1–3 and
7; rung 6 carries only four rules. Two rules appear on rung 8 only as their
*final* check (OC-5, TN-4) — these are the residual convention-shaped rules,
and both sit at boundaries types cannot reach (the FFI edge; a human-written
soundness argument). They are the honest floor of the approach.

### rust_arkitect: honest fit

- **Use for:** the four intra-crate boundary rules (PR-3, PR-4, SF-2 belt,
  SF-5) inside the 23k-LOC `graph` crate and the `facts` crate, where module
  seams are invisible to Cargo.
- **Due diligence before planning:** it is a young crate. Confirm the current
  DSL, and test whether it catches fully-qualified paths
  (`crate::x::y()` without a `use`) and macro-generated imports —
  source-parsing tools often miss both. If it misses them, either accept the
  gap (the compiler rungs still hold) or add a grep-level xtask backstop for
  the specific modules.
- **Keep the rule count small.** Every rung-6 rule must answer "why can't
  this be a crate seam or sealed type (rungs 1–2)?" in the matrix. If the
  answer is "it could", move it. rust_arkitect is a net, not a home.

### Dogfooding and the circularity boundary

`soll check` already has a policy-enforcement design
(`docs/superpowers/specs/2026-05-30-forbidden-provisions-policy-design.md`,
tri-state provisions + `[policy]`). Extending `[policy]` with
module-dependency rules would make soll its own ArchUnit — a product feature
on infrastructure that already exists, and strictly more capable than
rust_arkitect (resolved cross-crate edges, workspace topology, facts). Pursue
it, with one hard boundary: **rules guarding the soundness machinery itself
must be enforced by independent tools** (compiler, trybuild, rust_arkitect),
because soll's graph is built by the very machinery those rules protect — a
bug that breaks edge extraction could simultaneously break the check that
would have caught it. `soll check` is the long-term net for everything else,
and running both tools over the same rules is a free differential
integration test of soll.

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
6. rust_arkitect due diligence (see honest-fit section): does the current
   version catch fully-qualified and macro-generated imports? Decide the
   backstop policy before P3 planning.
7. Where does the traceability matrix live — generated by `check-arch` from
   the per-brief `## Enforcement` tables (single source of truth in the
   briefs), or a standalone checked-in table the briefs reference?
8. `crates/arch-tests` vs. per-crate `tests/arch.rs` files — one home for all
   fence tests, or fences co-located with what they guard?

## Success criteria for this review

- Every interplay gap G1–G10 has a written decision or a named owner.
- The trusted base fits on one page and every row has a containment mechanism
  in some plan's scope.
- The edges-without-syntax inventory has no row marked "silence."
- Every rule ID in the measure briefs' `## Enforcement` tables maps to an
  executable check in the traceability matrix; every rung-6 rule documents
  why it cannot live on rungs 1–3; convention-shaped residual rules (OC-5,
  TN-4) carry explicit waivers.
- The three new CI lanes (release-mode, fuzz, oracle) are costed and
  accepted, or descoped with a recorded decision.
