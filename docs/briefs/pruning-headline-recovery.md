# Brief — Pruning Headline Recovery: Explain-First Diagnostics + Getting Messy Repos to ≥ 0.7

> Brainstorming input. Successor to
> [soundness-shadow-validation.md](soundness-shadow-validation.md), driven by its
> empirical results. Architectural substrate:
> [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md) and the
> per-measure soundness briefs it indexes.

## Why this exists

The shadow validation run answered both of its questions:

| repo           | n   | sound   | misses | median pruning |
|----------------|-----|---------|--------|----------------|
| effect (messy) | 102 | 102/102 | 0      | 0.006          |
| nest (messy)   | 100 | 100/100 | 0      | 0.797          |
| trpc (clean)   | 106 | 105/106 | 1      | 0.915          |
| vite (messy)   | 102 | 102/102 | 0      | 0.085          |
| vue (messy)    | 103 | 103/103 | 0      | 0.887          |
| **TOTAL**      | 513 | 512/513 | 1      | —              |

**The soundness claim survived** (512/513; the single trpc miss is a bug with its
own follow-up — see Preconditions). **The pruning headline did not.** On 2 of the
4 messy repos, soll prunes essentially nothing: effect keeps 99.4% of the suite
per change, vite keeps 91.5%. A tool that selects everything is sound by
construction and useless by construction.

Worse: **we cannot currently explain those numbers.** When an affected set
explodes to the whole repo, soll emits the set and nothing else. We don't know
whether effect's 0.006 is a deopt storm, an unpierced barrel hub, config fan-in,
or genuinely dense coupling that no sound file-level analyzer can prune. Until we
can read the *cause* of a blast radius off soll's own output, every pruning
"improvement" is a guess.

Hence two goals, strictly ordered:

1. **Explain-first diagnostics** — make soll able to attribute every inflated
   affected set to specific edges, files, and deopts.
2. **Pruning recovery** — use those diagnostics to drive effect and vite to a
   **per-repo median pruning ≥ 0.7**, without regressing soundness.

## Preconditions (must land first, not in scope here)

1. **The trpc underselection miss is fixed.** One miss falsifies the soundness
   claim as stated; building pruning improvements on top of an unsound baseline
   would optimize the wrong invariant. The miss gets its own root-cause +
   fix follow-up per the original brief's bar (resolver gap or missing deopt;
   zero-miss, no allow-list).
2. **The soundness-by-construction family is concluded** — polarity reducers,
   `Coverage` verdicts, drop-bomb deopt tokens + ledger, sealed finalization,
   ⊤ node, runner oracles ([soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md)).
   This is not ceremony; it is the substrate both goals stand on:
   - The **deopt ledger** is the primary data source the diagnostics read from —
     "this affected set is inflated because deopt X fired at file Y" is only
     answerable if deopts are forget-proof and attributed.
   - `PruningReducer` is the **only legal mechanism** for shrinking a selection.
     Every Lever-A improvement below must be expressed as a pruning reducer with
     a justification, or it doesn't ship.

## Goal 1 — explain-first diagnostics

Sequenced in two stages: internal investigation surface first (we need it to hit
the 0.7 target), designed from day one to graduate into a user-facing product
feature.

### Stage (a): investigation surface

For a given change set, soll must be able to answer:

- **Path witness:** *why is file X in the affected set?* Emit a concrete
  shortest/representative import path from a changed seed to X, edge by edge,
  with the raw specifier and resolution kind for each hop.
- **Dominant-hub attribution:** which edges/files contribute the most to the
  affected set's size? Report the top-k cut points — "removing edge
  `foo.ts → packages/effect/src/index.ts` would drop 4,800 files from this set."
  Dominator-tree or edge-betweenness style analysis over the reachable subgraph.
- **Deopt ledger summary:** which deopts fired for this change, where, and how
  many files each one pulled in. Distinguish "inflated by conservative deopt"
  from "inflated by real edges."
- **Fan-in/fan-out profile:** per-repo hub census (barrels, index files, config
  files, test setup files) with reachable-set sizes, so repo-level pathologies
  are visible before any specific change is analyzed.

Output contract: same JSON envelope discipline as `soll affected` / `soll
inspect`, so the shadow harness and `scripts/` tooling can consume it directly.

### Stage (b): user-facing graduation

The same machinery becomes `soll why <file> [--changed <files...>]` and a
`soll explain` blast-radius report: the "your codebase is getting less
analyzable and here is exactly where and what it costs" surface from the
original brief's painkiller framing. Stage (b) ships only after Stage (a) has
proven the outputs against effect/vite; its exact CLI shape is a design question
for the plan, not this brief. The design constraint that binds Stage (a) is:
**no throwaway formats** — investigation outputs must be the same data the
product feature will render.

## Goal 2 — per-repo median pruning ≥ 0.7 on effect and vite

Target interpretation is strict: **each** repo's median must clear 0.7 —
nest (0.797), vue (0.887), and trpc (0.915) already do; effect (0.006) and
vite (0.085) must be recovered individually. No pooling, no averaging away the
worst cases.

Two levers, investigated and **reported separately** — we do not yet know how
far each reaches, and the honest answer may be "Lever A alone cannot get effect
past X":

### Lever A — soll improvements (day-one / pre-remediation)

Candidate hypotheses to confirm or kill *with the Stage-(a) diagnostics, not by
intuition*:

- **Barrel / re-export narrowing:** a change to one export of a barrel currently
  taints every importer of the barrel. Narrow re-export edges to the specific
  re-exported bindings ([20-reexport-edges](20-reexport-edges.md) groundwork).
- **Export-level (symbol-level) edges:** file-level granularity may be the
  binding constraint on effect (one package, hundreds of modules, everything
  transitively reachable through `effect/index`). Assess cost/soundness of
  binding-level dependency edges as a pruning reducer.
- **Type-only import handling:** `import type` edges that provably cannot alter
  runtime test outcomes may be prunable under a justified reducer (soundness
  argument required: emitted-JS equivalence).
- **Deopt storms:** ledger may show a handful of deopt reasons (dynamic imports,
  unresolved specifiers, config files) accounting for most inflation; each is a
  targeted resolver or collector fix.
- **Config / test-setup fan-in:** shared vitest/jest configs and setup files
  make every test depend on them; finer-grained config-change classification
  ([out-of-band-config-tracking](out-of-band-config-tracking.md),
  [jest-config-deps](jest-config-deps.md)) may reclaim large fractions.

**Hard constraint:** every Lever-A change is a `PruningReducer` with a stated
justification, and the full 513-change shadow corpus is re-run after each lever
lands. Any new underselection miss reverts the lever. Pruning gains are never
traded against soundness.

### Lever B — soll-guided remediation

The metric-becomes-product story: point the Stage-(a) diagnostics at the repo,
let them rank the hub/barrel/config pathologies by pruning payoff, apply a
**bounded** remediation pass (time-boxed; changes limited to import structure —
no behavioral edits), and re-measure. Deliverable metric: *median pruning after
N hours of soll-guided effort*, with N reported honestly.

Lever B doubles as validation of Stage (b): if the diagnostics can't guide a
motivated engineer to the highest-payoff fixes quickly, the user-facing feature
isn't ready.

## Method

1. Reuse the pinned shadow-validation harness and corpus (same repos, same
   commits, same 513 changes) — results must be comparable to the baseline
   table above.
2. Build Stage-(a) diagnostics; dump per-change attribution for every effect and
   vite sample.
3. Classify each low-pruning change into a **cause taxonomy** (deopt reason,
   barrel hub, config fan-in, type-only edge, genuine dense coupling, …). The
   taxonomy is an output, not an input — extend it as the data demands.
4. Map causes → levers; rank levers by expected pruning recovery per unit of
   effort.
5. Land levers one at a time; after each, re-run the full corpus and record
   (miss count, per-repo median). Stop when effect and vite clear 0.7 or when
   remaining causes are demonstrated to be genuine coupling.
6. For Lever B: run the bounded remediation pass on a branch of each repo,
   guided only by the diagnostics output, and re-measure on the same corpus
   replayed onto the remediated tree.

## Deliverables

- **Cause taxonomy + per-repo breakdown:** for effect and vite, what fraction of
  the inflation is attributable to each cause — the first honest answer to "is
  0.006 soll's fault or effect's architecture?"
- **Stage-(a) diagnostics** shipped behind the standard JSON contract, with the
  Stage-(b) graduation path documented.
- **Two pruning numbers per repo**, tracked separately: median after Lever A
  only (pre-remediation), and median after Lever A + bounded Lever B — target
  ≥ 0.7 on at least one, with an explicit statement of how far pure soll
  improvements reach.
- **Soundness regression evidence:** full-corpus shadow re-run after every
  lever; final report shows 0 misses maintained (given the trpc precondition).
- A short writeup mirroring the shadow-validation brief: what recovered, what
  didn't, and whether the pruning headline is now true on messy repos.

## Non-goals

- **Fixing the trpc miss** — precondition, separately scoped.
- **Landing the soundness-by-construction measures** — precondition, already
  briefed and planned elsewhere.
- **Shipping the polished `soll why` UX** — Stage (b)'s CLI/report design is
  follow-up; this brief only requires that Stage (a) outputs graduate cleanly.
- **Unbounded repo remediation** — Lever B is time-boxed and import-structure
  only; we are not adopting effect or vite as maintenance projects.
- **New benchmark infrastructure** — the existing pinned harness is reused as-is.

## Open questions

1. **Granularity ceiling:** if the cause taxonomy shows effect's inflation is
   dominated by genuine file-level coupling, is export-level edge analysis in
   scope for Lever A, or is that a separate architectural brief? (Expected: the
   data decides; if export-level is required, it gets its own brief and this
   one reports the ceiling honestly.)
2. **Lever B time box:** what is N? Proposal: one engineer-day per repo,
   revisable once the diagnostics show the payoff curve.
3. **Type-only pruning soundness argument:** does emitted-JS equivalence hold
   under all tsconfig variants present in the corpus (e.g.
   `verbatimModuleSyntax`, decorators + `emitDecoratorMetadata`)? Must be
   settled before that reducer ships.
