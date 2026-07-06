# Review Resolutions — Soundness Family (2026-07-05)

Decision register from the brainstorm over all blocker/major findings in
`2026-07-05-review-{sf,dt,vt,tn,pr,oc,aggregate}.md`. Every blocker and
major maps to a decision below. Minor/nit findings are deferred to
planning. Status: **approved; spec edits applied in the same change.**

## Forks (user-decided)

| ID | Decision | Findings resolved |
|----|----------|-------------------|
| A1 | **Full `DeoptReason` payloads persist** in both caches (`CachedFileFact`, `GraphCacheFile`), serde-serialized. `DeoptEntry` (tag+location) is an output/report projection only — never a storage format. | AG-R1, TN-R3, VT-R2 |
| B1 | **Final mode model built from SF day one:** `mode: sound \| unsound` + `expanded: bool`. `degraded` never ships; SF property 5 is defined directly on `expanded`. `unsound` derivation dormant until OC's `ProvisionAudit`. All specs re-pointed now (real revision markers); OC step 3 shrinks to "wire ProvisionAudit". | AG-R2, AG-R6, OC-R6 |
| C-i | **Schema-bump ownership:** SF's plan owns the complete `GraphCacheFile` change (sealed outcome + full-payload deopt map + per-node `AnalysisOrigin` bit). DT's plan owns the complete `CachedFileFact` change (full-payload deopts). VT adds manifest fields only. Two coordinated bumps total. | DT-R7, VT-R7, AG-R4, VT-R3 |
| C-ii-b | **Granular cache invalidation replaces VT decision 8's whole-store source hash.** Each analyzer (parser-per-language, each collector) declares `VERSION: u32`. CI holds per-analyzer source-hash snapshots: source change ⇒ PR must bump `VERSION` (invalidates) or re-bless the snapshot (explicit "no behavioral change" assertion, diff-visible — a T10-style recorded waiver). Warm validity is per-file: hit valid iff the file's routed analyzer set + versions match what the fact recorded. Upgrades stay warm except files whose analyzers actually changed. | VT-R1, VT-R4 (reshaped), user long-term requirement |
| D1 | **Hard ordering:** DT lands as specced (`ctx.deopt` on `ReducerContext`); PR step 1 becomes "rename/narrow `ReducerContext` → `AdditiveCtx`" (facade carries over); PR strictly after DT completes; PR's early-landing latitude struck. | PR-R1, AG-R3 |
| J1-a | **Two deliberate default flips, listed:** `resolve.tsconfig-paths` and `resolve.package-manager` flip to default-on (class `AdditiveCore`); the "no user-visible default flips" claim is amended to name exactly these two. `package-manager` added to the coverage table. | OC-R1, OC-R2 |

## Cluster fixes (approved as recommended)

| ID | Fix | Findings |
|----|-----|----------|
| E1 | `apply_batch(self)` stays consuming; spec shows the deconstructing move threading the deopt map | SF-R1 |
| E2 | Identity 1a partition mechanism: `HashMap<RecordId, DischargeState>` built during the run; check = counts | SF-R2 |
| E3 | Warm load trusts persisted identity outcomes (decision 8); "checked on warm path too" wording deleted; cold≡warm CI property is the cross-check | SF-R3 |
| E4 | Finalize is infallible-signature; release records `ConservationViolation` → conservative; debug/CI `debug_assert!` panics are the surfacing mechanism | SF-R4 |
| E5 | `Sealed<T>` gains private `_seal: ()` | SF-R5 |
| E6 | Explicit `DeoptScope::Query` class: minted fresh per `affected()` call, never persisted; identity-2 cold≡warm holds by deterministic recomputation | SF-R6, SF-R7 |
| E7 | New rule SF-10: placeholder-edge removal only via `refine` (rung 2 visibility + trybuild + SF-2 arkitect extension) | SF-R8 |
| F1 | `add_edge` → `pub(crate)`; `EdgeKind::Unresolved` construction confined; staged closure — DT ships arkitect rule, full compiler fence arrives with PR's `AdditiveCtx` (cross-ref PR-1/PR-4) | DT-R1, DT-R2 |
| F2 | Drop-bomb habitat defined: a `DeoptSink` dropped with unfolded deopts; legal discharge = folded ∨ retracted | DT-R3 |
| F3 | Obligation tie-break total order `(span_len, start, obligation_index)`; zero-width claim spans discharge nothing | DT-R4 |
| F4 | Airbag: `SeqCst` swap at seal + re-check at output-write; CLI race-free via rayon join happens-before; watch-mode one-batch lag documented | DT-R5 |
| F5 | `lostTruncated: bool` beside the capped detail buffer | DT-R6 |
| F6 | `ConservationViolation` enumerates per-identity tags `conservation-violation-{record,seed,node,taint}` | DT-R8 |
| F7 | `ResolutionSucceeded` is mode-neutral accounting: excluded from `expanded` derivation, `taint_effect() = None` | DT-R9 |
| G1 | Sibling machinery rephrased in explicit future tense with owners; manifest carries a plain store-format version (DT's bump), no phantom constant | VT-R1 |
| G2 | Hashing determinism applies to CI snapshots only (sorted paths, raw bytes, LF via `.gitattributes`); runtime key = declared versions | VT-R4 |
| G3 | `extract_fact` returns `FileFact` infallibly; failure paths construct a deopt-fact; `Inert` masquerade unrepresentable (rung 2) | VT-R5 |
| G4 | `Coverage::partial` non-emptiness: `debug_assert!` at the single mint + property test (decision 9 stands) | VT-R6 |
| H1 | Viral propagation documented: `barrel_forward_symbols` wildcards targets reached `BarrelUnconditional` | TN-R1 |
| H2 | Structural weld: `taint_effect()` = `if coverage_impact() == Opacifying { Taints(Global) } else { per-variant }`; seal check stays as belt | TN-R2 |
| H3 | TN-2 relabeled rung 7 (by-construction note); rung-2 claim removed | TN-R4 |
| I1 | "Physically incapable" scoped: graph structure unremovable by construction; annotation channel bounded by polarity fence with stated limits | PR-R2 |
| I2 | `replace_owned` meeting foreign-provenance incident edges → `ConservationViolation` deopt, never silent removal | PR-R3 |
| I3 | xtask grep backstop for `mint_prune_gate_write` callers ships with PR; arkitect FQ-call spike stays in SF plan | PR-R4 |
| I4 | Prune application = query-local exclusion set consulted by the BFS; sealed graph never mutated | PR-R5 |
| I5 | Rung-4 API snapshot asserts the mint absent from `soll-plugin` public surface | PR-R6 |
| J2 | "Fixed by light" rewritten: silence is the bug (fixed unconditionally); enablement of tool provisions stays user choice — judgment revision owned explicitly | OC-R3 |
| J3 | Anchors become cheap content predicates (workspaces field, `"imports"` key, embedded package.json config keys); OC-8 docs enumerate known non-anchor configs | OC-R4, OC-R9 |
| J4 | OC spec states the T6 rewrite explicitly | OC-R5 |
| J5 | Golden test: derived defaults == checked-in per-provision snapshot | OC-R7 |
| J6 | Verification substeps for `vitest --list` / `jest --listTests` in migration step 5; confirm `06-tsc-oracle` status before citing | OC-R8 |
| AG5 | Aggregate G4 disposition cites DT decisions 1+2+3+7 | AG-R5 |

## Cross-document consequences

- VT's fingerprint section is rewritten for C-ii-b (per-analyzer versions,
  bump-or-bless CI, per-file validity); VT-4's rule text follows.
- The aggregate review updates: mode-model section (B1 markers now real),
  G2 disposition (C-ii-b), schema coordination (C-i), sequencing (D1),
  T8/T10 rows (bump-or-bless waiver), AG5 cite.
- Minor/nit findings (23+11) remain open in the review files for planning
  triage; none are design-invalidating.
