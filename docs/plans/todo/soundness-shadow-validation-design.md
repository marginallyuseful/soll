# Design Notes — Soundness Shadow Validation

Companion to the implementation plan (`soundness-shadow-validation.json`) and the
brief (`docs/briefs/soundness-shadow-validation.md`). The brief says _what_ we're
measuring and _why_; this document explains the _design choices_ the plan encodes and
the reasoning behind them — what could have been done differently, and why the plan
lands where it does.

---

## 1. The thing being measured shapes everything

We are producing exactly two numbers:

- **(a) underselection count** — does soll ever prune a test a real change-induced
  failure would have caught? The bar is literally zero.
- **(b) median day-one pruning on messy repos** — is the headline honest where the pain
  actually lives?

Both are _empirical claims about soll's output_, not features of soll. That single fact
drives the central design decision: the validation harness must be **independent of soll's
internals**. It treats `soll affected` as a black box and checks its output against ground
truth derived from running real test suites. If the harness shared code or assumptions with
the resolver, a resolver blind spot could hide in the validator too, and number (a) would
be self-confirming. So the harness lives outside the Rust workspace, in `scripts/shadow/`,
and talks to soll only through its CLI envelope (SHADOW-005).

---

## 2. Why a TypeScript harness, not a Rust crate

The existing OSS integration layer (`crates/integration-tests`, `RepoFixture`,
`cargo xtask check-repo`) is Rust, and the brief even references its pinning convention.
The obvious move would be to extend it. We deliberately don't, for three reasons:

1. **The work is process orchestration over JS toolchains.** Each repo's ground truth comes
   from running _that repo's own test suite_ — jest, vitest, node:test — at two commits and
   reading JUnit/TAP. That is shelling out to `npm test`, parsing test-runner output, and
   calling `gh`. Rust buys nothing here; TS is the native habitat.
2. **The brief forbids building a product.** "Not a reusable benchmark product or dashboard
   — one-shot validation." A set of small, focused `scripts/shadow/*.ts` modules matches that
   constraint better than a new crate with the ceremony (README, public API, docblocks,
   workspace wiring) the repo's conventions impose on crates.
3. **Precedent exists.** `scripts/__tests__/*.test.ts` with `bun:test` is an established
   pattern (e.g. `check-ci-preview-tap.test.ts`), so the harness fits without inventing a
   new home.

The cost we accept: these tests are **not** picked up by `cargo xtask verify`'s bun lane
(which only globs `packages/*`). Each task therefore carries its own `bun test scripts/...`
verify command. For a throwaway harness that's the right trade; if this ever graduated to a
permanent fixture we'd promote it into a package so verify covers it.

---

## 3. Separating trust-critical logic from orchestration

The plan splits sharply between **pure functions** (phases 1–2) and **side-effectful
orchestration** (phase 3). This isn't tidiness for its own sake — it's about where bugs are
dangerous.

A bug in the comparator or the flip-set logic doesn't crash; it silently produces a _wrong
soundness verdict_. A false "sound" is the worst possible outcome of this whole exercise:
we'd ship a claim the data doesn't support. So the three functions that decide soundness —
`computeFlips` (SHADOW-002), `compareSelection` (SHADOW-003), `aggregate`/`validateReport`
(SHADOW-004) — are pure, take plain arrays, and are exhaustively unit-tested with inline
fixtures. No git, no network, no subprocess.

Conversely, `replayChange` (SHADOW-008) is _only_ glue: check out base, run suite, check out
head, run suite, then hand off to the already-trusted pure functions. Its one piece of novel
behavior (git/process orchestration) is covered by an integration test against a throwaway
temp git repo with an injectable suite runner — we verify the wiring without needing the live
OSS corpus or a built soll binary in the unit loop.

This is why `runSuite` and `sollBin` are injectable in `ReplayDeps`: it keeps the orchestrator
testable in isolation and keeps the slow, networked, environment-dependent parts out of the
fast test loop.

---

## 4. The ground-truth definition is the experiment's spine

`computeFlips` (SHADOW-002) encodes what counts as a "true failure," and its edge cases are
deliberate, not incidental:

- **pass↔fail flips count.** That's the core signal — a test whose outcome the change moved.
- **head-only failing tests count.** A PR that adds a test which fails is a real change-induced
  failure soll must select the file for.
- **skips never count on their own.** A test going pass→skip isn't a regression; counting it
  would inflate the flip set and produce _false_ soundness misses (penalizing soll for a
  flip that isn't real). We bias the flip definition toward _only genuine failures_ precisely
  because number (a) is unforgiving: every flip we declare, soll must have selected, so a
  loose definition manufactures fake violations.

This is the subtlest correctness call in the plan, which is why SHADOW-002 is its own task
with its own test matrix rather than folded into the comparator.

The two ground-truth _sources_ (replay vs. red-CI) feed the same `computeFlips`/`compare`
pipeline, so they're interchangeable inputs producing uniform `ChangeRecord`s. Replay is the
high-volume source (gets us to the ~50–100 samples needed for a meaningful median); red-CI is
the high-signal source (every reproducible red commit is a real shipped regression — the
strongest probe for underselection). Mutation testing was dropped: synthetic faults don't
exercise the _kinds_ of changes (re-exports, barrels, ambient merges) where we actually doubt
the resolver, so it would add cost without sharpening either number.

---

## 5. The comparator's semantics, and why they're exact

`compareSelection` (SHADOW-003) defines soundness as **`selected ⊇ flips`** — a superset
check, not equality. Over-selection is fine (it only costs CI minutes, the thing we're trying
to reduce); under-selection is the violation. `misses = flips \ selected` makes each violation
concrete and attributable.

`prunedFraction = (totalTests - selected.length) / totalTests` is the honest day-one number:
fraction of the suite soll let you skip. We compute it per change and take the **median over
messy repos only** for the headline (SHADOW-004) — averages would let one huge clean repo
flatter the result, and the brief's whole point is the messy case.

The `selected > totalTests` invariant throw exists because that condition means the id schemes
disagree (selection and flips are counting different universes). Failing loudly there prevents
a silent miscount from poisoning every number downstream — see the id-scheme risk in §8.

---

## 6. Enforcing the strict-zero bar in code, not prose

The brief's hardest decision — strictly zero misses, no allow-list, un-coverable constructs
must _deopt and warn_ rather than silently prune — is enforced mechanically. `validateReport`
(SHADOW-004) fails if _any_ miss is left `untagged`, and SHADOW-010 forces every miss to be
classified as either:

- **`resolver-gap`** — soll should have resolved this and didn't (a bug to fix), or
- **`missing-deopt`** — an un-coverable construct soll should have conservatively
  over-selected on and surfaced to the user, but instead pruned.

This turns "zero misses" from an aspiration into a gate: you cannot produce a passing report
that hides an unexplained miss. Fixing the tagged misses is explicitly out of scope (follow-up
work), but _acknowledging and classifying every one_ is mandatory. The `check-report` verify
command is that gate.

---

## 7. Why two tasks break the TDD schema (and that's honest)

SHADOW-009 (run the experiment) and SHADOW-010 (tag + write up) don't fit the plan schema's
TDD shape, and the plan says so rather than faking it:

- **SHADOW-009 is operator work.** It's multi-session, network-bound, and needs per-repo
  environment setup plus two full suite runs per sampled change. It cannot be a single agent
  session, so its `timebound` is honestly "no." Its verify gate is **artifact validity**
  (`bun scripts/shadow.ts check-results` confirms a schema-conformant results file exists for
  every repo), not a test suite. The `test_file` field points at the harness integration test
  the run depends on, because the schema requires the field — flagged in `notes`.
- **SHADOW-010 is analysis + writing.** The code it leans on (aggregate/validate) is already
  tested in SHADOW-004; the human deliverable is the root-cause tagging and the narrative
  verdict. Its gate is `check-report`.

Forcing these into a `cargo nextest` shape would have meant inventing fake tests. The plan
keeps them honest and gates them on the artifacts the brief actually asks for.

---

## 8. Threats to validity the design has to defend against

- **Flaky tests masquerading as flips.** A nondeterministic test flips pass↔fail without any
  code cause, manufacturing a false soundness miss. Mitigation lives in SHADOW-009's procedure:
  establish a green baseline with N repeated runs and quarantine nondeterministic tests _before_
  sampling. The flip definition's exclusion of skip-only transitions also reduces noise.
- **Id-scheme mismatch.** The selected set (from soll's affected files → test-file paths,
  SHADOW-005) and the flip set (from test-runner output, SHADOW-002) must name tests in
  compatible universes. The plan pins the test-file id to the repo-relative path on both sides,
  and the comparator's invariant throw (§5) catches a divergence loudly instead of silently
  under/over-counting. This is the single most likely way to get _wrong_ numbers, which is why
  it's called out explicitly in SHADOW-005's contract.
- **Red-CI reproducibility funnel.** Most red CI runs are infra/flake/non-reproducible. The
  miner (SHADOW-006) filters to failure-conclusion _test_ workflows and dedupes by head sha,
  but local reproducibility is a human gate in SHADOW-009 — we keep only commits whose failing
  test reproduces on our machine. The open sub-question (minimum reproducible red-commit count
  before falling back to replay-only) is left for execution time because it depends on what the
  corpus actually yields.
- **soll version drift.** The selection adapter takes an explicit `sollBin`/`SOLL_BIN` so the
  experiment pins one binary across all repos; otherwise number (a) wouldn't be attributable to
  a single resolver state.
- **Sampling bias.** ~50–100 changes per repo across history (not just recent or just one area)
  keeps the median from reflecting a single hot path.

---

## 9. What's deliberately not in the plan

- **No remediation.** Discovered resolver gaps are tagged, not fixed. Fixes are separate work
  scoped from the tagged miss list.
- **No mutation/fault injection.** Deferred per §4.
- **No dashboard / reusable product.** One-shot scripts, deleted-or-archived after the verdict.
- **No objective "messiness" score.** Curated selection with written justification per repo is
  sufficient (resolved in the brief); a scoring system would be product-building.
