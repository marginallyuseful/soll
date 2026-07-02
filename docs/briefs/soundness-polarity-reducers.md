# Brief — Polarity-Typed Reducer Extension Points

> Brainstorming input. Part of the soundness-by-construction family; see
> [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md) for the
> cross-measure review.

## Why this exists

`GraphReducer::reduce(&self, ctx: &mut ReducerContext)` hands every reducer —
including plugin-contributed ones — a fully mutable graph. The trait docs say it
plainly: reducers "may add, remove, or modify edges and nodes"
(`crates/graph/src/reducer/traits.rs`). That means **every extension point holds
underselection power**: any reducer, present or future, first-party or plugin,
can silently remove an edge and shrink an affected set with no trace.

The set of code that can shrink selection should be small, enumerable, and
audited. Today it is unbounded and implicit.

## Suggested mechanism

Split the reducer contract by *capability* (polarity), not by pipeline phase:

```rust
/// Cannot underselect, by construction: the context physically exposes
/// only add_node / add_edge / annotate / read. No removal methods exist.
pub trait AdditiveReducer {
    fn reduce(&self, ctx: &mut AdditiveCtx<'_>);
}

/// The ONLY trait allowed to shrink anything. Does not mutate the graph:
/// returns prunes with justifications; the core applies them, records them
/// in the soundness ledger, and can run the reducer in shadow/audit mode.
pub trait PruningReducer {
    fn prune(&self, graph: &ImportGraph) -> Vec<Prune>;
}

pub struct Prune {
    pub target: PruneTarget,          // edge, or (change, importer) pair
    pub justification: Justification, // e.g. SymbolNotConsumed { symbol, edge }
}
```

Consequences:

- A plugin author **cannot** write an underselecting reducer by accident — the
  additive context has no API for it. This protects the population most likely
  to violate conventions (future contributors, third-party plugins).
- The complete audit surface for "where can we underselect?" becomes
  `grep 'impl PruningReducer'` — enumerable, reviewable.
- Each `PruningReducer` is **shadow-checkable**: the pipeline can compute
  prunes without applying them, diff filtered-vs-full affected sets, and
  sample-verify justifications in CI / OSS integration runs.

Migration inventory: nearly every existing graph reducer is additive
(Jest/Vitest/Bun config wiring, `TsconfigDepReducer`, `BundlerReducer`,
`ViteConfigReducer`, `CssPipelineReducer`, `PlaywrightConfigReducer`,
`BrowserTestReducer`). The pruning set is tiny: barrel symbol-filtering
(currently embedded in `AffectedSet::compute`'s BFS, not even a reducer),
`RustTestFilter`, and test classification.

## Trade-offs

- **Public API break.** `ReducerContext` is threaded through every reducer, the
  pipeline, and `soll-plugin`. Splitting contexts touches all of them; plugin
  authors must migrate.
- **Refinement is not cleanly additive.** Replacing an `Unresolved` placeholder
  edge with a `Resolved` edge is remove+add — and it *narrows* what would
  otherwise be conservatively treated (a would-be ⊤ edge). Refinement is
  pruning-flavored. Options: a third `refine` capability with strict rules
  (same `from`, must discharge a deopt), or route it through `PruningReducer`.
- **Justification cost on the hot path.** Barrel filtering runs inside the BFS
  hot loop. Materializing per-prune justification objects may cost; mitigations:
  cheap enum justifications, sampling-only verification, or justification-on-
  demand (closure/thunk).
- **Shadow mode doubles affected-set computation** when enabled — acceptable
  for CI audits, not for the local hot path.
- **Pipeline composition complexity** grows: separate vecs and ordering rules
  per polarity in `compose_pipeline`.

## Gaps (what this does not catch)

- **Missing additive edges.** A reducer that fails to add an edge it should
  have added underselects, and no capability split can see an absent call.
  That failure class belongs to conservation identities and verdict types
  (see [soundness-sealed-finalization.md](soundness-sealed-finalization.md),
  [soundness-verdict-types.md](soundness-verdict-types.md)).
- **Annotations as a pruning side-channel.** The `BARREL` annotation, written
  by an enrichment reducer, gates the pruning BFS. An additive/enrichment
  reducer can therefore influence pruning without holding pruning capability.
  Annotation keys that feed prunes need polarity declarations too.
- **Legitimate removal uses.** The trait docs mention "cycle breaking, barrel
  collapsing" — an inventory of genuine removal use-cases is needed before the
  additive context can claim to be sufficient.
- **JS boundary.** napi consumers can post-filter the affected set in
  JavaScript; Rust capabilities do not reach across the FFI.

## Enforcement

Rule IDs feed the traceability matrix; rungs are defined in the enforcement
ladder in [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md).

| ID | Rule | Enforcement |
|----|------|-------------|
| PR-1 | `AdditiveCtx` exposes no removal/replacement methods | Rung 2 (API surface); rung 3 trybuild: `additive_ctx_remove_edge.rs` expects E0599 |
| PR-2 | `PruningReducer` cannot be implemented outside sanctioned modules | Rung 2 (sealed supertrait token — third-party impls don't compile); rung 3 trybuild: external impl case |
| PR-3 | Within `soll-graph`, only `pruning/` names `Prune`/`Justification` | Rung 6 (rust_arkitect import rule) |
| PR-4 | Additive builtins never import graph-mutation internals | Rung 6 (rust_arkitect) |
| PR-5 | Pruning-gating annotation keys require a `PruneWriteToken` only the pruning module can mint | Rung 2 (capability token) — closes G6 |
| PR-6 | Every applied prune is ledger-recorded | Rung 2 (`apply_prunes(&mut SoundnessLedger, …)` is the sole applier); rung 7 property: applied prunes ⊆ ledger entries |
| PR-7 | Shadow audit: full closure minus filtered set equals exactly the justified prunes | Rung 7 (differential property test; CI/OSS integration runs) |
| PR-8 | The `PruningReducer` impl inventory is a reviewed, checked-in snapshot | Rung 8 (`xtask check-arch` snapshot diff) |

Note PR-2 upgrades this brief's `grep impl PruningReducer` audit surface from
a grep to a compiler guarantee: sealing makes third-party pruning impls
impossible, and PR-8 makes first-party additions a reviewed diff.

## Open questions for brainstorming

1. Where should barrel symbol-filtering live — stay inside `AffectedSet::compute`
   (formalized as a pruning pass with justifications) or extracted into a
   `PruningReducer`? The BFS constraint-propagation is stateful in a way the
   trait shape above may not fit.
2. What are the exact semantics of a `refine` capability, and is it worth a
   third trait vs. folding into pruning?
3. How are annotation keys polarity-declared, and does the pipeline enforce
   that pruning-gating annotations only come from declared writers?
4. Justification representation: how much proof is enough for the sampler to
   verify (`SymbolNotConsumed` needs the edge + symbol table access)?
5. Shadow-mode wiring: per-reducer flag in `soll.toml`? Only in
   `cargo xtask check-repo` / OSS integration runs?

## Related briefs

- Justifications must be ⊤-taint-aware: [soundness-top-node.md](soundness-top-node.md)
- Prunes are recorded via the ledger: [soundness-deopt-tokens.md](soundness-deopt-tokens.md)
- Aggregate interplay: [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md)
