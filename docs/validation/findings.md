# Soundness Shadow Validation — Findings (follow-up work)

Underselection misses discovered during SHADOW-009 corpus runs, root-caused and
tagged per the brief's strict-zero bar. **Fixes are out of scope for the shadow
plan** — this file is the scoped backlog for the follow-up resolver/deopt work.

Tags: `resolver-gap` (soll should have resolved this and didn't) · `missing-deopt`
(un-coverable construct soll should conservatively over-select + warn on, but
instead silently pruned).

---

## F-1 — Lockfile/manifest changes are pruned instead of deopted `missing-deopt`

**Repo:** trpc · **Change:** `c257e87401` — `chore(deps): bump undici 8.0.1 → 8.5.0`
· **Source:** red-ci (trpc `main` test workflow, reproduced 3/3 locally)

**Symptom.** The commit's diff is `pnpm-lock.yaml` **only** (no source files).
`standalone.http2.test.ts` — which exercises undici's http2 path — reproducibly
fails at head. soll selected **zero** test files, so the broken test was pruned:
a genuine underselection miss.

**Root cause.** `soll affected --changed pnpm-lock.yaml` propagates to no tests
(returns only the lockfile itself). soll's import graph has no model for
"a dependency's version changed → re-run everything that transitively depends on
that dependency." Dependency-manifest changes are outside the graph's universe.

**Required fix (later).** Treat changes to dependency manifests / lockfiles
(`pnpm-lock.yaml`, `package-lock.json`, `package.json` dependency fields, and the
Cargo/Gradle/Composer equivalents) as a **deopt**: conservatively over-select the
affected package's dependents (or the whole workspace) and surface a warning that
the change is not import-graph-coverable — never silently prune. This upholds the
strict-zero bar: un-coverable constructs deopt-and-warn rather than prune.

**Verification hook.** Re-running the trpc red-ci probe (`c257e87401`) after the
fix must yield `selected ⊇ {standalone.http2.test.ts}` (sound = true).

---

## Harness refinement (not a soundness miss)

- **`selectRedCandidates` workflow pattern is too narrow.** trpc's test workflow
  is named `main`, which `/test|ci|check|unit|e2e/i` doesn't match. The operator
  identified it by hand for SHADOW-009. If the harness graduates beyond one-shot,
  make the test-workflow pattern a per-repo `RepoConfig` field.
</content>

- **Red-CI miner is GitHub-Actions-only.** nest runs its test suite on CircleCI
  (`.circleci/config.yml`), not GH Actions, so `selectRedCandidates` (built on
  `gh run list`) cannot mine its red commits — nest is replay-only in practice.
  A general harness would need a CI-provider abstraction (GH Actions + CircleCI +
  …) to obtain red-CI probes uniformly. Also, trpc's test workflow is named `main`,
  which the miner's `/test|ci|check|unit|e2e/` name filter misses (operator-identified).

## F-2 — Harness id scheme breaks on historical per-package test configs `RESOLVED`

Discovered attempting a full-history trpc backtest. Pre-consolidation trpc (early
vitest era, ~2024) used **per-package vitest configs** (`packages/*/vitest.config.ts`),
so JUnit `<testsuite>` carries a **package-relative** `name` (`server/methodOverride.test.ts`)
and **no `file=` attribute**. `parseJUnit` falls back to that package-relative name, but
soll's selected ids are repo-relative (`packages/tests/server/methodOverride.test.ts`),
so `compareSelection` reports **false misses** for every such file (verified: soll *did*
select `formData.test.tsx` when a commit changed it; the "miss" was only the missing
`packages/tests/` prefix). The pinned era uses one root vitest config → repo-relative
names → clean, which is why the recent 106-change trpc run had no such artifacts.

**Impact.** The current harness produces valid soundness numbers only where JUnit ids are
repo-relative. A full-history backtest across test-config restructures is invalid until
fixed.

**Fix (DONE, commit 914664f4).** `normalizeFlipIds(flips, testFiles)` in the replay
driver suffix-matches package-relative JUnit paths against the glob-enumerated repo-relative
`testFiles` universe (unique-suffix resolution; throws on ambiguity). This enabled the trpc
full-history (vitest-era) backtest — 173 replay changes across 2024-03..2026-06.

**Scope note.** Even after the fix, pre-2024-03 trpc predates vitest entirely (jest era)
and needs a separate per-era harness config; and the vitest-era backtest is ~17 h of
compute (258 commits at ~4 min/change for legacy deps).

## Harness capability — per-era test setups (older frameworks)

The registry now supports **`RepoConfig.priorEras`** (`TestSetupEra[]`): a repo can declare
older test-framework eras, each with its own `suiteCommand`/`reportGlob`/`testFileGlob`/
`reportFormat` (+ informational `nodeVersion`). `resolveSetup(repo, commitDate)` picks the era
whose window contains a replayed commit (first era with `commitDate < until`, else the current
top-level config); `replayChange` resolves it from the HEAD commit's committer date. This lets a
single backtest span a repo's framework changes.

**trpc `jest` era added** (until 2023-02-19): `pnpm --filter @trpc/server exec jest` + injected
`jest-junit`, `packages/server/src/**/*.test.ts`. **Not runnable under Node 24** — old pnpm 7 hits
`ERR_INVALID_THIS` and jest wants Node ^16, so executing the jest era requires an operator to
activate an era-appropriate runtime (e.g. `mise`/`nvm` Node 16) before replaying pre-2023 commits.
`nodeVersion` on the era documents this but is not enforced by the harness. The vitest era
(2023-02 → pin) runs today. The pnpm+jest era (2022-07 → 2023-02) is now ALSO backtested (35
changes) via Node 16 (`mise exec node@16`) + `reportBaseDir` normalization + jest-junit
`addFileAttribute`. Floor = pnpm adoption (2022-07); pre-2022-07 (yarn/npm, Node 12-14) is
infeasible on this arch (Node 14 won't build). trpc corpus: 206 changes across both eras.
