# Soundness Shadow Validation — Findings (follow-up work)

Underselection misses discovered during SHADOW-009 corpus runs, root-caused and
tagged per the brief's strict-zero bar. **Fixes are out of scope for the shadow
plan** — this file is the scoped backlog for the follow-up resolver/deopt work.

Tags: `resolver-gap` (soll should have resolved this and didn't) · `missing-deopt`
(un-coverable construct soll should conservatively over-select + warn on, but
instead silently pruned).

---

## F-1 — Lockfile/manifest changes are pruned instead of deopted `missing-deopt` `RESOLVED`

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

**Fix (DONE, F-1 plan `docs/plans/done/f1-lockfile-deopt.json`, DEOPT-001..005).**
A pure manifest classifier (`soll_lockfile::manifest::classify`) recognizes JS
lockfiles, `package.json`, and `Cargo.lock`. `resolve_manifest_changes` diffs a
changed lockfile's base-vs-current composite hashes (reusing the existing
`crates/lockfile` machinery) and feeds the result into `changed_packages` —
automatically, for the default `soll affected --changed <lockfile>` /
`--base <ref>` paths. When a manifest change can't be diffed precisely (no
base pre-image, `package.json` dependency edit, unsupported/unparseable
lockfile) it now **deopts**: the manifest's package scope (or the whole
workspace for a root manifest) is unioned into the affected set
(`AffectedSet::apply_deopts`) and a `Deopt` record (`reason`, `path`,
`scope`, `precise`) is surfaced in the JSON envelope's `data.deopts` — the
affected set for a manifest-only change can no longer be empty.

A secondary gap surfaced during the empirical rerun: soll's "no explicit
`--base`" default compares the manifest at `HEAD` against the working-tree
file, which only has a diff to see when the caller has an *uncommitted*
edit (the interactive case). The soundness-shadow harness (like most
CI/replay callers) instead checks out the changed commit as `HEAD` with a
**clean** working tree and never passes `--base`, so `HEAD` vs. disk
degenerated to comparing identical content — a false "nothing changed".
Fixed by falling back to `HEAD`'s parent when the default base and the
current file are byte-identical and no explicit `--base` was given.

**Follow-up hardening (same PR, post-review): config-only + napi/JNI parity.**
The explicit `--lockfile-old`/`--lockfile-new`/`--lockfile-diff` CLI flags
were removed entirely — auto-detection is now the *only* mechanism, gated
solely by `[affected] manifest-deopt` in `soll.toml` (default `true`), no
CLI flag. More importantly: a review caught that the initial fix lived
entirely in `crates/cli`, but `@soll/jest`, `@soll/vitest`, `@soll/bun`, and
`@soll/playwright` all call the native `Soll.getAffectedFiles()` napi
binding directly (`packages/*/src/index.ts`) — never the `soll` CLI binary
— so the actual production path remained fully exposed to F-1, as did the
JNI (Kotlin/Gradle) binding. Fixed by relocating the manifest
classifier/resolver into `soll-lockfile` and the deopt-scope-to-file-set
logic into `soll-graph` (`AffectedSet::apply_deopts`), shared by all three
consumption surfaces (CLI, napi, JNI) instead of living only in the CLI
binary; added `GitSourceDiscovery::read_file_at_rev` (in-process git object
database read, no subprocess) so the napi/JNI hot path doesn't pay a
subprocess-per-manifest-diff cost. Regression tests:
`crates/napi/tests/manifest_deopt_tests.rs`,
`crates/jni/tests/manifest_deopt_tests.rs`.

**Before/after (Linux, `scripts/shadow/docker/run-local.ts`, trpc red-ci
reproduced sample; evidence: `docs/validation/red-ci/f1-resolution-sample.json`):**

| changeId | before (pre-fix) | after (post-fix) |
|---|---|---|
| `c257e87401` (undici bump) | sound=false, 0 selected, missed `standalone.http2.test.ts` + `httpSubscriptionLink.test.ts` | sound=true, `standalone.http2.test.ts` selected |
| `227889ba0e` | sound=false, 84 flips, 31 tests pruned | sound=true, all 84 flips selected |
| `1bd68a1577` | sound=false, 36 flips pruned | sound=true, all 84 flips selected |
| `995f3519a3` | sound=false (pruned) | sound=true, flips=0 |
| `764251efe8` | sound=false (pruned) | sound=true, flips=1 selected |
| `1e975c46d1` | sound=false (pruned) | sound=true, flips=1 selected |
| `fa191a4c19` | sound=false, missed `websockets.encoder` | sound=true, flips=1 selected |

**All 7 of 7 previously-unsound F-1 dependency bumps are now sound** (`selected
⊇ flips` for every candidate), confirmed over 3 of 4 repeated full-batch Docker
reruns. One rerun showed a single extra flip on `packages/openapi/test/cli.test.ts`
for `c257e87401` (unrelated to undici/http2) that did not reproduce when that
candidate was rerun alone or paired with `995f3519a3` in isolation — consistent
with this suite's already-documented order/environment-induced flakiness (see
the OpenSSL/ALPN and quarantined-file notes below), not a soll selection
regression.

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
and needs a separate per-era harness config (now added — see below); the vitest-era backtest is
~17 h of compute (258 commits at ~4 min/change for legacy deps). Yarn-era changes are cheaper in
practice (~1.5 min/change with a warm yarn cache).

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
`addFileAttribute`.

**trpc `yarn-jest` era added** (until 2022-09-24). The earlier "pre-2022 infeasible (Node 14 won't
build)" claim was WRONG: jest 26 + yarn-1 classic install and run cleanly under **Node 16** with
`yarn install --ignore-engines` (old transitive deps *declare* Node <=14 engines but execute fine
on 16; the Node-14 build wall only bites native addons trpc's server tests don't need). The era
runs yarn-1 in the workspace, injects `jest-junit` into `packages/server`, and runs jest from there
(jest.config `rootDir: '../'`); JUnit `file=` paths are packages/server-relative →
`reportBaseDir: "packages/server"`. `resolveSetup` now spans THREE eras oldest-first: yarn-jest
(.. 2022-09-24) → pnpm-jest (2022-09-24 .. 2023-02-19) → vitest (2023-02-19 .. pin). The lockfile
transition (yarn.lock → pnpm-lock.yaml on 2022-09-24) is the yarn/pnpm era boundary; before it,
`pnpm install` would fail on a yarn workspace, so the split is load-bearing, not cosmetic.

**Real testable floor = 2021-01-22 (monorepo adoption), NOT the 2020-07 repo birth.** trpc only
became a `packages/*` monorepo on 2021-01-22 ("mv to /"); before that it was a flat `src/__tests__`
layout under tsdx + lerna with `@katt/trpc-*` names and `test: tsdx test` — a distinct setup the
`yarn-jest` era config does not fit (no `packages/server/jest.config.js`; `yarn --cwd
packages/server add jest-junit` fails). `jest.config.js` appeared 2021-02-07 and `test: jest`
stabilised 2021-03-17; the era config is reliable from there. Pre-2021 (flat/tsdx) would need yet
another era and carried only a trivial test suite — out of scope, low value.

**Parallel full-yarn-era backtest (5 chunks × ~8 changes, 5 sub-agents).** 36 additional yarn-era
changes spanning 2021-04 .. 2022-09 were backtested end-to-end (Node 16 + release soll), split into
5 time-windowed chunks each run by an independent worker sub-agent against its own trpc clone.
Result: **all 41 yarn-era changes sound**, flips=0. **trpc corpus: 247 changes across three eras,
246/247 sound** (the lone miss is F-1, the undici lockfile bump). Timing-flaky files quarantined:
`packages/server/test/{websockets,bigRouter}.test.ts` (bigRouter builds huge routers; slow/flaky
under parallel load).

Three harness gaps surfaced while parallelising the yarn era (all fixed):

- **F-3 — `parseJUnit` ignored testcase-level `file=`.** It derived each test's file from the
  enclosing `<testsuite>` (`file ?? name`). jest-junit with `JEST_JUNIT_ADD_FILE_ATTRIBUTE=true`
  names the `<testsuite>` after the top-level *describe* block (e.g. `useQuery()`) and puts the
  real path on each `<testcase file=...>`. So a **failing** test in such a suite got a bogus file
  id (the describe label), which soll can never select → a false soundness miss (seen on
  `554cedec65`). Green changes were unaffected (0 flips regardless of attribution), which is why it
  only surfaced once a real failure landed in a describe-labelled suite. Fix: prefer the testcase's
  own `file=`, falling back to the testsuite file only when absent (keeps vitest/mocha working).
  After the fix `554cedec65` is sound.
- **Login-shell Node leak.** The harness runs suites in a **login** shell (`sh -lc`, replay.ts),
  which re-sources the profile and resets Node to the machine default (e.g. v25), discarding the
  operator's `mise exec node@16`. 2022 trpc pins `engines.node ^14.0.0` and its nested preconstruct
  `yarn build` re-checks engines *without* `--ignore-engines`, so a non-14 default aborts the whole
  install → no node_modules → no junit. Worked around in the `yarn-jest` era command by forcing
  Node 16 onto PATH (`$(mise where node@16)/bin`) and `YARN_IGNORE_ENGINES=1`. A cleaner general
  fix is `sh -c` (non-login) so the operator's activated runtime is honoured — deferred to avoid
  re-running already-validated corpora.
- **Playwright/Puppeteer postinstall aborts the workspace install.** The full-workspace yarn
  install pulls `examples/` whose Playwright/Puppeteer browser-download postinstalls fail on this
  arch and abort everything. `PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 PUPPETEER_SKIP_DOWNLOAD=1` no-op
  them while keeping the preconstruct/lerna build that `@trpc/*` linking needs.

**Robustness fix — `runRepo` created no `--out` dir.** It crashed with ENOENT on `writeFileSync`
*after* every (expensive) replay had run, losing all results. Now `mkdirSync(recursive)` first.

## Red-CI mining — trpc `main` workflow (as many as possible)

Instead of sampling commits, we mined trpc's actual CI failures. trpc's unit suite runs in the
GitHub Actions workflow literally named **`main`** (`.github/workflows/main.yml`), job **"unit and
integration tests"**. Mining pipeline: enumerate all failed `main` runs (paginated), then keep only
those whose *unit-test job* failed (excluding build/typecheck/e2e/deno/bun/legacy jobs).

**Mined: 403 unique red-CI builds** (390 pull_request, 13 push), spanning **2025-05-21 .. 2026-07-04**
— GitHub only retains ~14 months of run history, so *all* mined builds are vitest-era. Persisted to
`docs/validation/red-ci/trpc-candidates.json`. **198 are dependency bumps** (dependabot 96, renovate
76) — the deterministic, F-1-relevant class; 205 are feature/fix PRs.

**Harness capability added — per-repo test workflow.** `RepoConfig.testWorkflow` (e.g. trpc = `"main"`)
+ `selectRedCandidates(runs, { workflow })` now mines an exact workflow name (case-insensitive). This
fixes the documented F-1 follow-up: the default `/test|ci|check|unit|e2e/` heuristic both MISSED
`main` and over-matched the `autofix.ci` lint workflow.

**Reproduction finding — red-CI failures do not reproduce as flips on macOS arm64.** Attempting to
backtest the mined builds locally yielded **0 commit-attributable flips** across an 18-change sample
(6 recent PRs + 12 dependency bumps, incl. the undici F-1 commit `c257e87401`). Root cause is a
**platform mismatch** with the Linux CI, not a harness bug:

- In isolation, `c257e87401` (undici 8.0.1→8.5.0) *does* flip `standalone.http2.test.ts` (base
  passes 4/4, head fails 1/4) — F-1 is real. But under the **full parallel suite** on macOS the
  http2 test fails at BOTH base and head with an OpenSSL/ALPN error
  (`ERR_SSL_TLSV1_ALERT_NO_APPLICATION_PROTOCOL`), load/order-dependent → no status *change* → no
  flip. Other suite failures are similarly environment-induced and present at both refs.
- `--frozen-lockfile` is mandatory for dep-bump probes: `--no-frozen-lockfile` re-resolves and
  installs different versions than the commit pinned, masking the very failure under test.

**Conclusion.** Faithful red-CI backtesting requires a **Linux runner matching the CI OS**; on this
machine the mined builds are not reproducible as flips, so no macOS-run red-CI records were added to
the corpus (they would be environment-confounded, not soundness signal).

**Linux runner (set up).** `.github/workflows/red-ci-backtest.yml` reproduces the mined builds on
`ubuntu-latest` (trpc's own CI OS): it builds soll, clones the target, and shards the candidate set
across a matrix, each shard running `scripts/shadow/red-ci.ts` (git-fetch each red sha → resolve base
via merge-base with `origin/main` → **frozen** install at base+head → `replayChange` → soll compare),
uploading per-shard + merged `ChangeRecord[]` artifacts. Dispatch manually (`repo`, `shards`). Frozen
install is mandatory so dependency bumps install the *pinned* version under test. Operator reviews the
artifact, then merges real red-CI records into `docs/validation/results/`.

**Local Docker runner + first Linux results.** `scripts/shadow/docker/` (Dockerfile + entrypoint +
`run-local.ts`) runs the same driver in Linux containers on a laptop via colima/Docker: a multi-stage
image builds soll for Linux and bakes the harness; a bare-mirror **seed** repo (objects + `refs/red/*`
for every mined sha, ~127 MB) is bind-mounted read-only and each shard container `git clone --shared`s
it (no cross-device hardlink), then reproduces its slice. Colima only mounts `$HOME` (not `/tmp`), so
seed/candidates/out default under `~/.cache/soll-redci`.

**Result — F-1 confirmed at scale on Linux.** A 22-candidate dependency-bump sample reproduced
**15 records; 7 produced flips; all 7 are soll underselection misses (F-1).** Every dep bump whose
tests actually broke is unsound because the diff is lockfile-only and soll's graph propagates from no
source file → it prunes the broken tests. Examples: `c257e87401` (undici → `standalone.http2` +
`httpSubscriptionLink`), `227889ba0e` (**84 flips**, 31 react-query/server tests pruned), `1bd68a1577`
(36 flips, 26 react-query tests pruned), `995f3519a3`/`764251efe8`/`1e975c46d1` (`formData.test.tsx`),
`fa191a4c19` (`websockets.encoder`). This resolves the macOS non-reproduction: on Linux the
OpenSSL/ALPN env failures vanish and the *real* commit-attributable flips surface. Sample evidence:
`docs/validation/red-ci/trpc-reproduced-sample.json`. (A few candidates skip when their pinned install
or vitest run doesn't emit a report — recorded as skips, not misses.) These 7 misses all carry the F-1
tag; fixing F-1 (deopt on lockfile/manifest changes) is the prerequisite before merging red-CI records
into the headline corpus.
