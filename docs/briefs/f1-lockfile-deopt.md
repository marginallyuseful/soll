# Brief — F-1: Deopt on dependency-manifest / lockfile changes

## Problem

Soll's `affected` command silently prunes **dependency-manifest changes** to an empty
(or self-only) set. When a change touches only a lockfile (`pnpm-lock.yaml`,
`package-lock.json`, `yarn.lock`, `bun.lock`) or a `package.json` dependency field —
no `.ts`/`.tsx` source file — the affected-set BFS propagates from nothing, so
`soll affected --changed pnpm-lock.yaml` returns just the lockfile itself. Every test
that depends on the changed dependency is pruned. This is a **false negative** — the
one error class Soll's design forbids (`docs/concept.md`: "never false negatives").

### Evidence (soundness-shadow, validated on Linux)

Reproducing trpc's real red-CI dependency-bump failures in Linux containers
(`scripts/shadow/docker/`, `docs/validation/red-ci/trpc-reproduced-sample.json`)
found **7 of 7 reproduced dependency bumps are soll underselection misses**:

- `c257e87401` (undici bump) → breaks `standalone.http2.test.ts` + `httpSubscriptionLink.test.ts`; soll selected neither.
- `227889ba0e` → **84 flips**, 31 react-query/server tests broken and pruned.
- `1bd68a1577` → 36 flips, 26 react-query tests pruned.
- `995f3519a3` / `764251efe8` / `1e975c46d1` → `formData.test.tsx` pruned; `fa191a4c19` → `websockets.encoder` pruned.

In each case the diff is lockfile-only, so soll's graph has no seed → it prunes the
broken tests. This is F-1, first recorded in `docs/validation/findings.md`.

## Root cause

The lockfile machinery already exists and is correct — the prior plan
`docs/plans/done/lockfile-dependency-changes.json` (LOCK-001..012, brief
`docs/briefs/12-lockfile-dependency-changes.md`) shipped: lockfile parsers for all JS
formats (`crates/lockfile`), composite dependency hashing, `diff_lockfiles`, the
`ExternalEdge`/`external_imported_by` graph index, and `AffectedSet::compute_with_deps`.

**But it only fires behind explicit flags.** `resolve_changed_packages(args)` in
`crates/cli/src/main.rs` returns changed packages **only** when
`--lockfile-old/--lockfile-new` or `--lockfile-diff` is passed. It ignores `--changed`
and `--base`. So the natural invocations — `soll affected --changed pnpm-lock.yaml` and
`soll affected --base <ref>` (whose git diff includes a lockfile) — never populate
`changed_packages`, and the lockfile is treated as an inert file. The capability is
built but unreachable on the default path.

## Design

Make lockfile/manifest handling **automatic and non-pruning**, mirroring the existing
GitHub-Actions deopt precedent (`compute_affected_jobs` in `main.rs`: diff the changed
file against `base_ref` via `git_show_base`, and fall back to "all jobs changed" when
no base version exists).

1. **Detect dependency manifests in the changed set.** A classifier recognizes
   lockfiles (`pnpm-lock.yaml`, `package-lock.json`, `yarn.lock`, `bun.lock`) and
   `package.json`. Applied to both explicit `--changed` paths and, when `--base` is
   used, the git-diffed changed files.

2. **Precise path (preferred).** For each changed lockfile with a resolvable base
   pre-image (`git_show_base(base, path)`, defaulting base to `HEAD`), diff old-vs-new
   composite hashes via the existing `parse_and_hash` + `diff_lockfiles`, and merge the
   result into `changed_packages`. `compute_with_deps` then propagates through
   `external_imported_by` to the importing source files — the exact, narrow answer.
   This closes the trpc red-CI cases (supported `pnpm-lock.yaml`, base available).

3. **Conservative deopt (safety net).** When a manifest change cannot be diffed
   precisely — no base pre-image, unsupported/unparseable lockfile, or a bare
   `package.json` dependency-field edit — deopt: mark the manifest's **package scope**
   affected (root manifest → whole workspace; package-local manifest → that package's
   files) and record a **deopt warning**. Never leave a manifest-only change with an
   empty selection. Over-selection is acceptable; under-selection is not.

4. **Surface the deopt.** Add a `deopts` list to the affected JSON envelope
   (`{ reason: "dependency-manifest-change", path, scope: "workspace"|"package", precise: bool }`)
   so consumers (and the shadow harness) can see when the result is a conservative
   over-select vs a precise propagation. This upholds "deopt-and-warn, never silently
   prune."

### Non-goals / out of scope

- Precise **`package.json` dependency-field** diffing (which packages changed from a
  manifest edit alone). Deopt-to-package-scope + warn is the sound baseline here.
- Precise **Cargo.lock / Gradle / Composer** diffing. Add these to the manifest
  classifier so they *deopt* (sound), but precise per-language lockfile diffing is a
  separate follow-up (brief 12 Gap 5).
- Changes to the lockfile parsers, composite hashing, or `compute_with_deps` — reused
  as-is.
- PnP / hoisting per-workspace precision (brief 12 Gaps 3/6) — unchanged.

## Acceptance

- **Unit:** manifest classifier; auto-diff of a changed lockfile against a base ref
  populates `changed_packages`; conservative deopt fires (with a warning) when no base
  / unsupported / `package.json`-only; a manifest-only change is never pruned to empty.
- **Integration:** a fixture repo where a lockfile bump to a package imported by file
  `A` yields `A` (and its dependents) in the affected set with no explicit lockfile
  flags; a `package.json` dep edit yields the package scope + a deopt warning.
- **Empirical gate (the real bar):** re-run the Linux red-CI reproduced sample
  (`bun scripts/shadow/docker/run-local.ts --candidates <the 7 F-1 shas>`); all 7
  previously-unsound dependency bumps must become **sound** (`selected ⊇ flips`), e.g.
  `c257e87401` must select `standalone.http2.test.ts`. Record the flip in
  `docs/validation/findings.md` (F-1 → resolved).

## Risks / tradeoffs

- **Over-selection on deopt.** A root-lockfile change with no base pre-image selects
  the whole workspace. Correct (sound) but coarse; the precise path avoids it whenever
  a base + supported parser exist, which is the common case.
- **Base-ref availability.** Interactive use diffs working-tree vs `HEAD`; CI/replay
  passes `--base <ref>`. When neither yields a pre-image (brand-new lockfile), deopt.
- **Envelope change.** Adding `deopts` is additive; existing consumers ignore it.
