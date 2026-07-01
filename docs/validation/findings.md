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
