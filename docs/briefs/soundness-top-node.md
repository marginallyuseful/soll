# Brief — The ⊤ (Unknown) Node: Deopts With Automatic Teeth

> Brainstorming input. Part of the soundness-by-construction family; see
> [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md) for the
> cross-measure review.

## Why this exists

Recording a deopt and expanding the affected set are separate acts today, and
every site decides both independently — which is how we got collectors that do
neither. The concept doc promises "graceful conservative fallback," but there
is no mechanism that *makes* a recorded deopt conservative. The affected-set
math must consume deopts automatically, so that recording one **is** the
conservative expansion, with no second decision left to forget.

Lattice framing: the import graph is a may-depend approximation. An
unanalyzable import target is ⊤ (top) — "could be anything." Files that import
⊤ may be affected by any change.

## Suggested mechanism

- A synthetic ⊤ node exists in every graph. A file whose `Coverage` is
  `Opaque`, or `Partial` with target-unknown deopts (non-literal dynamic
  import, macro-generated imports, unresolved specifier), gets an edge
  `F → ⊤`.
- **BFS semantics:** for any non-empty change set, ⊤ is affected; therefore
  every ⊤-importer is affected; therefore their dependents (including their
  tests) are selected. Direction check: `F` imports something unknowable → any
  change might affect `F` → `F` must be in every affected set until the
  construct is fixed.
- **Cost becomes visible and attributable.** `soll diagnose` and
  `affected --explain` report: "these 3 files pin themselves into every
  affected set because of `import(x)` at `src/foo.ts:42` — fix to restore
  pruning." This is the user-side pit of success: the remediation incentive
  loop the concept doc promises ("suggestions for making code more statically
  analyzable") acquires economic teeth. Deopt density becomes a measurable,
  improvable code-health metric per repo.
- **Scoped tops (design option):** instead of one global ⊤, deopt-class-scoped
  tops soften the blast radius while staying sound — e.g. an unresolved
  *relative* specifier can only point inside the repo near its origin, so a
  directory-subtree-scoped ⊤ suffices; a dynamic import in an app package
  might warrant a workspace-package-scoped ⊤. Each scope narrowing is a
  soundness argument that must be written down and reviewed.

## Trade-offs

- **Pruning collapse on messy repos.** Many ⊤-tainted files → selection
  approaches "run everything." That is *honest* — the repo genuinely isn't
  statically analyzable — but it tanks the headline pruning number from the
  shadow-validation brief on exactly the messy repos the pitch targets. The
  scoped-top design trades complexity for recovered value; the shadow harness
  should measure pruning with and without ⊤ to quantify what deopt density
  actually costs per repo.
- **Interplay with pruning reducers.** Barrel symbol-filtering must never
  prune the last path connecting a ⊤-tainted file to a test — justifications
  must be taint-aware. This is the sharpest cross-measure rule; see the
  aggregate brief.
- **Cache shape.** ⊤ edges derive from verdicts: are they materialized into
  cached edges (schema change, invalidation on verdict change) or recomputed
  from verdicts at graph-build time (cheaper to keep consistent)?
- **Explain noise.** Every affected-set explanation on a messy repo will be
  dominated by ⊤ chains; the explain UX needs aggregation ("14 files via
  dynamic-import taint") or it reads as mysterious over-selection.

## Gaps (what this does not catch)

- **⊤ is only as good as deopt production.** A construct that never produces a
  deopt never taints. ⊤ is the *consumer* end; verdicts, tokens, and
  conservation are the producers. No deopt in → no teeth out.
- **Unknown importers (reverse-⊤).** ⊤ models "F imports something unknown."
  It does not model "something unknown imports F" — e.g. codegen or external
  consumers reading files outside the graph. A reverse-top is conceivable but
  likely out of scope; record as a known non-goal or design it now.
- **Type-only taint.** A ⊤ edge from a type-only context arguably shouldn't
  propagate runtime-test selection; but distinguishing that reintroduces the
  type/value ambiguity the concept doc flags. Default conservative (taint
  anyway) unless argued otherwise.

## Enforcement

Rule IDs feed the traceability matrix; rungs are defined in the enforcement
ladder in [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md).

| ID | Rule | Enforcement |
|----|------|-------------|
| TN-1 | For any non-empty change set, affected ⊇ ⊤-importers ∪ their transitive dependents | Rung 7 (property test over random graphs with ⊤ edges) |
| TN-2 | No prune severs a path from a ⊤-tainted node to a test | Rung 2 (the prune applier is the sole pruning entry point and checks taint); rung 7 (runtime applier check + reachability-preservation property test) — closes G1 |
| TN-3 | Every `Opaque` / target-unknown `Partial` verdict yields a ⊤ edge | Rung 7 (finalize-time verdict/⊤-edge balance check — a fourth conservation identity) |
| TN-4 | Scope-narrowed tops require a written, reviewed soundness argument | Rung 8 (xtask: scoped-top registry with doc links — an unregistered scoped ⊤ fails CI) |
| TN-5 | Changed external packages mark ⊤ affected | Rung 7 (unit + property tests on `compute_with_deps`) |

TN-3 is the load-bearing rule: it welds the producer side (verdicts) to the
consumer side (⊤) so "recorded but toothless" deopts are structurally
impossible, not just discouraged.

## Open questions for brainstorming

1. Global ⊤ first, scoped tops later — or design the scope lattice now
   (global / package / directory-subtree / language)? What's the review
   process for a scope-narrowing soundness argument?
2. Materialized ⊤ edges vs. verdict-derived at build time — which keeps
   cold/warm equivalence easiest to prove?
3. How does ⊤ interact with `compute_with_deps` (changed external packages) —
   is a changed package a change that "affects ⊤"? (It should be: any change,
   including lockfile-derived ones, makes ⊤ affected.)
4. Explain/diagnose UX: aggregation format for ⊤ chains; deopt-density metric
   definition ("N files, M% of graph, pinned by K constructs").
5. Should type-only ⊤ edges exist (`is_type_only` on the edge) with different
   propagation, or is that premature precision?

## Related briefs

- Verdicts that create ⊤ edges: [soundness-verdict-types.md](soundness-verdict-types.md)
- The taint-vs-pruning rule: [soundness-polarity-reducers.md](soundness-polarity-reducers.md)
  and [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md)
- The honesty-number tension: [soundness-shadow-validation.md](soundness-shadow-validation.md)
