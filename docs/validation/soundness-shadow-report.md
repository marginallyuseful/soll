# Soundness Shadow Validation — Report

Companion data: `docs/validation/report.json` (machine), `docs/validation/results/*.json`
(per-repo `ChangeRecord[]`), `docs/validation/quarantine/*.json` (per-repo flake sets),
`docs/validation/miss-tags.json` (miss root-cause tags), `docs/validation/findings.md`
(follow-up fixes). Gates: `bun scripts/shadow.ts check-results` and `check-report` both pass.

---

## Verdict

Two numbers, per the brief:

- **(a) Underselection misses: 1** across 118 sampled changes in 5 repos. It is **not** a
  resolver bug — it is a **`missing-deopt`**: soll silently pruned a test that a
  **dependency-lockfile-only** change broke, because dependency-manifest changes are
  outside its import-graph model. The strict-zero bar is **not met**, but the single
  violation is a known, bounded class with a clear fix (deopt on manifest changes),
  tracked as **F-1** in `findings.md`. Every other apparent miss was proven to be a
  flaky test or a test-harness artifact, not soll under-selecting.

- **(b) Median day-one pruning on messy repos: 80.0%** (pooled over 92 changes in the 4
  messy repos). This is honest but **highly coupling-dependent**: it ranges from ~0.6% on
  deeply-coupled foundational libraries (effect, vite) to ~81–90% on service/app-shaped
  monorepos (nest, vue). The headline is real where code is modular and collapses where a
  few root modules are depended on by nearly everything.

**Bottom line:** soll is sound on *code* changes across a messy real-world corpus (0
code-induced misses; the reproducible red-CI flips it saw were all selected). Its one
soundness gap is *dependency-manifest* changes, which it must learn to deopt on. The
pruning headline is trustworthy only with the caveat that coupling dominates it.

---

## Corpus

Five OSS TypeScript monorepos, each pinned to a concrete commit and reproducibility-vetted.
4 messy (decorator DI, conditional exports, barrels, deep coupling, mixed ESM/CJS) + 1 clean
contrast (trpc).

| repo | messy | pin | n | sources | median pruning |
|------|-------|-----|---|---------|----------------|
| trpc | no (contrast) | `340811ba53` | 26 | replay + red-ci | 0.940 |
| vue (vuejs/core) | yes | `c0606e9179` | 25 | replay | 0.899 |
| nest (nestjs/nest) | yes | `660a1249e3` | 25 | replay | 0.807 |
| vite (vitejs/vite) | yes | `869e8ead2e` | 27 | replay + red-ci | 0.088 |
| effect (Effect-TS/effect) | yes | `cfa2bbf7f2` | 15 | replay | 0.006 |

Total **118 changes, 117 sound (99.2%), 1 miss.**

---

## Methodology

**Black-box.** The harness (`scripts/shadow/`) never imports soll internals; it drives
`soll affected --changed <files>` as a subprocess and checks the output against ground
truth from running each repo's real suite. A resolver blind spot cannot hide in the
validator (design §1).

**Two ground-truth sources feeding one pipeline:**
- **Replay** (high volume → pruning): for a sampled commit, run the suite at `base=parent`
  and `head`, diff test-file outcomes (`computeFlips`), ask soll what it would select for
  the commit's changed files, and check `selected ⊇ flips` (`compareSelection`).
- **Red-CI** (high signal → soundness): mine failed CI runs (`gh run list` →
  `selectRedCandidates`), reproduce locally, and treat the reproducibly-failing tests as
  flips soll must have selected.

**Granularity.** Comparison is at **test-file** level; the selected-test id and the flip id
are both the repo-relative test-file path, so the two universes are the same namespace.
Every registry glob was re-vetted live to cover the exact JUnit classname universe.

**Flip definition (design §4):** a test file flips if its pass/fail outcome changed
base→head, or it newly fails at head. Skip-only transitions never count (they would
manufacture false misses).

**Trust-critical logic is pure and unit-tested** (`computeFlips`, `compareSelection`,
`aggregate`, parsers): 105 harness tests, 0 fail. Orchestration (`replayChange`, CLI) is
integration-tested against a throwaway git repo.

### Handling the three noise sources (this is where the honesty lives)

1. **Flaky tests.** Real suites are nondeterministic. Baselines were run 3× per repo; any
   file failing in any run was quarantined. Additionally, every apparent miss was put
   through a **re-run gate**: a real flip reproduces; a flake does not. This caught, e.g.,
   trpc `websockets`/`transforms` and effect `HttpApp.test.ts` flipping on commits that
   don't touch their code — soll was correct to skip them. Per-repo quarantine sets are in
   `docs/validation/quarantine/`.

2. **Environment-unreproducible tests.** effect's `sql-*` suites need live Postgres/MySQL/
   libsql; they can't be green locally and were quarantined (20 files total for effect).

3. **Dependency drift / no-reinstall artifacts.** Replaying history means `node_modules`
   can mismatch a checked-out commit. trpc/vue/effect reinstall **per checkout**; nest/vite
   share pinned deps across base+head (valid for pure-source commits, since dep-caused
   failures then cancel in the flip diff). This nuance was itself discovered empirically:
   effect's `0e46e24c` (removes an opentelemetry dep) produced a **reproducible 38-flip
   cascade** with pinned deps that **vanished (0 flips) once deps were installed per ref** —
   a harness artifact, not a soll miss.

---

## Number (a): soundness — 1 miss

### The miss — `trpc:c257e87401` → `missing-deopt`

`chore(deps): bump undici 8.0.1 → 8.5.0`. Diff is **`pnpm-lock.yaml` only**. The undici
http2 path regressed, so `packages/tests/server/adapters/standalone.http2.test.ts`
reproducibly fails at head (3/3 runs). `soll affected --changed pnpm-lock.yaml` propagates
to **zero** tests, so soll pruned the broken test. Root cause: soll's import graph has no
model for "a dependency version changed → re-run its dependents." **Fix (F-1):** treat
manifest/lockfile changes as a deopt — conservatively over-select + warn, never silently
prune. This upholds the brief's rule that un-coverable constructs deopt rather than prune.

### Soundness-positives (flips soll *did* catch)

Where genuine reproducible flips occurred, soll selected them:
- nest `53e1cc6360` — 1 flip, selected. Sound.
- vite `4c9520c48`, `b52d02e81b` (red-CI) — 1 flip each, selected. Sound.

### What was *not* a miss (proven flake/artifact)

trpc `websockets.test.ts` (×3 unrelated commits) and `transforms.test.ts`; effect
`HttpApp.test.ts` (×4); effect's 38-flip opentelemetry cascade. All disproven by the
re-run gate or by faithful reinstall.

---

## Number (b): day-one pruning on messy repos — median 80.0%

Pooled median `prunedFraction` over the 92 changes in the 4 messy repos = **0.800**.

| repo | messy | median pruning | n |
|------|-------|----------------|---|
| effect | yes | 0.6% | 15 |
| vite | yes | 8.8% | 27 |
| nest | yes | 80.7% | 25 |
| vue | yes | 89.9% | 25 |
| trpc | no | 94.0% | 26 |

**The distribution is the story, not the headline.** effect and vite are foundational
libraries whose `src` is a densely-connected root — most changes touch a module nearly the
whole suite transitively imports, so soll *correctly* over-selects ~90–99% of tests and
day-one pruning is near zero. nest and vue are service/component-shaped: changes are more
localized, so pruning is 80–90%. The pooled 80% median is buoyed by nest+vue's many
high-pruning changes outweighing vite+effect's low ones; a per-repo-median-of-medians view
would instead read ~0.45. Either way: **soll's value is real for modular codebases and
marginal for deeply-coupled foundational ones** — an honest, expected result.

---

## Threats to validity & caveats

- **Sample sizes** are 15–27 changes/repo (effect smaller due to ~2 min/change suite cost),
  below the brief's aspirational 50–100. Enough to establish the soundness signal and the
  coupling-driven pruning shape; not enough for a tight median CI.
- **Red-CI coverage is uneven.** vite (GH Actions, workflow "CI") mined cleanly. trpc's test
  workflow is named `main` (miner's `/test|ci|.../` pattern missed it; operator-identified).
  **nest runs tests on CircleCI**, unreachable by the `gh`-based miner → replay-only. vue/
  effect: replay-only. So the soundness probe is strongest on trpc/vite.
- **no-reinstall caveat** applies to nest/vite (see methodology §3): valid for the sampled
  pure-source commits (none surfaced artifacts), but dep-coupled commits there could in
  principle produce artifacts; effect/trpc/vue avoid this via per-checkout install.
- **Sampling** takes every Nth recent package-touching commit (recent to limit drift), not
  a uniform draw across all history.

---

## Harness changes made during execution (all reviewed/committed)

1. **Flake-quarantine hook** in the replay driver (implementer + spec + code-quality review).
2. **Force-checkout** (`git checkout -f`) — real suites regenerate tracked fixtures.
3. **Per-repo glob corrections** — every registry glob was wrong or imprecise until vetted
   against live JUnit output (trpc src-only; vue jsdom-project inflation; vite whole-workspace
   scope; effect nested packages).
4. **Per-checkout install** for trpc/vue/effect; documented no-reinstall for nest/vite.

## Follow-up

- **F-1** (`findings.md`): implement manifest/lockfile deopt to close the one soundness miss.
- Harness refinements (if this graduates beyond one-shot): per-repo CI-provider + workflow
  pattern for red-CI mining (CircleCI support for nest; `main`-named workflows).
