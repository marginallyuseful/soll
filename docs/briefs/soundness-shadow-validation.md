# Brief — Soundness Shadow Validation Against Real OSS TS Monorepos

## Why this exists

Two claims about Soll are still standing untested, and both are empirically checkable rather than arguable:

1. **Soundness on real TypeScript is a claim, not a proven property.** Structural typing,
   `any`, lying `as` casts, declaration merging, ambient types, decorators +
   `reflect-metadata` for DI, and the module-resolution swamp (ESM/CJS, tsconfig paths,
   conditional exports) all conspire against "I found every edge." We've built real
   resolution infrastructure, but "sound on arbitrary real-world TS" is asserted, not
   demonstrated.

2. **"Cut CI minutes" may be a vitamin, not a painkiller.** Even with trust solved, the
   line item isn't urgent unless the pruning is large *on messy codebases, day one,
   before any remediation*. "Save some compute" is weak; "your codebase is getting less
   analyzable and it's costing you measurable money" is a felt, attributable pain.

We can't reason our way to either answer. We have to shadow the tool against real
repositories and read the numbers off.

## The experiment

Shadow Soll against **5 real OSS TypeScript monorepos** that have meaningful PR history,
and produce exactly two numbers:

### (a) The soundness number — does Soll ever *underselect*?

For a population of real changes, does Soll ever fail to select a test that a true,
change-induced failure would have surfaced? **One real miss breaks the soundness claim.**
This number is binary in spirit (any miss is disqualifying) but we report the full count
and every individual miss with a root-cause tag.

This is the claim-validity number: it tells us whether the product is what we say it is.

**The bar is literally zero.** There is no documented allow-list of "constructs we never
claimed to cover." When Soll encounters a construct it cannot soundly resolve, the
correct behavior is to **deopt** — conservatively over-select (pull in the
potentially-affected tests rather than prune them) **and raise the situation to the
user** — never to silently underselect. A validation miss is therefore always one of two
bugs: (i) a resolver gap that should be fixed, or (ii) a missing deopt path that should
have fired conservatively and warned. Neither is acceptable to ship; both are findings.

### (b) The headline-honesty number — median pruning on the messy ones

What is the **median fraction of tests/files pruned**, on the *messy* repos, on *day one*,
*pre-remediation* (no annotations, no config tuning, no "fix your imports first")?

This is the honesty number: it tells us whether our headline is true for the repos that
actually have the pain, not just for clean exemplar projects.

## The crux: what counts as a "true failure" (ground-truth definition)

This single decision determines whether the experiment is valid. Most merged PRs are
green, so "select all failing tests" has no signal if we only replay green history. We
need a source of genuine change-induced test-outcome flips. Options:

1. **Differential full-suite replay (recommended).** For each sampled change (PR or
   commit), run the *full* suite at base and at head. The ground-truth affected set =
   tests whose pass/fail outcome or observable behavior flips between base and head.
   Soll is sound for that change iff its selected set ⊇ that flip set. Captures real
   regressions and real fixes; no fault injection needed. Expensive (two full runs per
   sample) and sensitive to flaky tests, which must be quarantined by repeated runs.

2. **Red-CI mining.** Mine the repo's own CI history for red commits/PRs that failed on
   **specific test cases** (not lint, build, or infra failures), and keep only the ones
   we can **reproduce locally** — the failing test must fail the same way on our machine
   at that commit. Ground truth = the tests that failed. Unambiguous and grounded in real
   regressions developers actually shipped; the cost is the filtering funnel (most red
   commits are infra/flake/non-reproducible) and the per-repo work to stand up enough
   environment to reproduce.

**Recommendation:** run both ground-truth sources and pool their changes.

- **(1) differential full-suite replay** as the primary, high-volume source — it scales
  to the ~50–100 changes per repo we need for a meaningful median and catches behavior
  flips, not just hard failures.
- **(2) red-CI mining** as the high-signal source — every reproducible red commit is a
  real, developer-shipped regression with a known failing test, which is the strongest
  possible probe for underselection. Invest in finding these per repo.

Mutation/fault injection is explicitly **out of scope for now** — mutants are synthetic
and don't prove soundness on the kinds of changes real PRs make.

## Repo selection

5 repos, deliberately skewed toward "messy," since (b) is about the painful case:

- At least 3 must be *messy*: heavy `any`, decorator-based DI, mixed ESM/CJS, tsconfig
  path aliases, conditional `exports`, barrel re-exports. These are the soundness traps
  and the pruning-headline proving ground.
- Each must have a runnable test suite locally (or a reproducible subset) and enough PR
  or commit history to sample ~50–100 changes.
- Pin every repo to a commit (reuse the `RepoFixture` pinning convention from
  `crates/integration-tests`).

Candidate pool to vet for local reproducibility: NestJS-based apps (decorator DI),
TypeORM consumers, Angular workspaces, Nx monorepos, Effect-TS, and similar. Final list
is an output of a reproducibility pre-screen, not assumed up front.

## Method (per repo)

1. Pin the repo; establish a green baseline full run and quarantine flaky tests
   (N repeated runs; drop tests with nondeterministic outcomes from ground truth).
2. Sample changes (PRs/commits) across the history.
3. For each change: compute Soll's selected set; compute the ground-truth flip set via
   the chosen methodology; record `selected ⊇ flip?` and the pruning fraction.
4. Every miss gets a root-cause tag mapped to a specific resolution gap (e.g.
   "ambient declaration merge", "conditional export not followed", "decorator metadata
   edge", "dynamic import").

## Deliverables

- **Number (a):** total underselection misses across all repos + changes, each with a
  root-cause tag (classified as either *resolver gap* or *missing-deopt*) and a minimal
  reproducer. Zero = soundness claim holds for this corpus; non-zero = the claim is false
  as stated and each miss is a follow-up bug (fix the resolver, or add a conservative
  deopt + user-facing warning for that construct).
- **Number (b):** median pruning fraction on the messy repos, day-one/pre-remediation,
  with the per-repo distribution (not just the aggregate).
- A short writeup: corpus, methodology choice, flake-handling, and an honest read on
  whether the soundness claim and the pruning headline survive contact with real code.

## Non-goals

- Not building a reusable benchmark product or dashboard — this is a one-shot validation.
- Not remediating discovered resolver gaps in this task — misses are *recorded and tagged*,
  not fixed here. Fixes are follow-up work scoped from the tagged miss list.
- Not tuning configs to flatter the pruning number — day-one/pre-remediation is the point.

## Decisions (resolved)

1. **Ground-truth methodology:** (1) differential full-suite replay as the primary
   high-volume source + (2) locally-reproducible red-CI commits with failing test cases
   as the high-signal source. Mutation/injection deferred. Open sub-question to settle
   during execution: the minimum reproducible red-commit count per repo before we treat
   that source as exhausted and fall back to replay alone.
2. **"Messy" threshold:** curated selection is sufficient — no objective messiness score
   required. We pick repos we know are messy by inspection (decorator DI, mixed ESM/CJS,
   path aliases, conditional exports, barrels) and justify each in the writeup.
3. **Sample size per repo:** ~50–100 changes per repo, confirmed.
4. **Disqualification bar:** strictly zero misses. No allow-list. Un-coverable constructs
   must trigger a conservative deopt plus a user-facing signal (see the soundness-number
   section above), never a silent prune. Designing those deopt paths is follow-up work
   scoped from the tagged miss list, not part of this validation.
