# Brief — Sealed Finalization & Conservation Identities

> Brainstorming input. Part of the soundness-by-construction family; see
> [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md) for the
> cross-measure review.

## Why this exists

Pipeline outputs are constructible without any accounting of what went in. The
deleted-file hole is the proof: unresolved imports produce placeholder edges
keyed by the **raw specifier** (`FileId(intern("./missing"))`,
`crates/graph/src/reducer/pipeline.rs:427`), while the affected-set BFS seeds
deleted files by their **root-relative path** — the IDs never meet, dependents
are silently unselected, and nothing anywhere notices that a changed path
matched nothing. Zero tests cover deletion (verified by grep across
graph/cli/integration tests).

Individual sites can't be trusted to reconcile inputs against outputs. The
reconciliation has to happen once, at a boundary no output can bypass.

## Suggested mechanism

`ImportGraph` and `AffectedSet` lose their public constructors. The only path
out of the pipeline:

```rust
impl PipelineFinalizer {
    pub fn finalize(self, ledger: SoundnessLedger)
        -> Result<(ImportGraph, SoundnessReport), ConservationError>;
}
```

`finalize` checks three **conservation identities**:

1. **Import-record conservation.** Every `ImportRecord` produced by parsing
   *plus* collector `ImportAction::Add`s must be accounted for as exactly one
   of {resolved edge, external edge, unresolved-placeholder edge + deopt}.
   `records_in == edges_out + deopts_out`, checked per file. Catches sites
   that never constructed a deopt token at all — the class drop bombs can't
   see.
2. **Seed conservation.** Every changed path must classify into
   {graph node, deleted-file handling, declared-ignored (explicit extension
   allowlist), deopt}. A changed file that silently matches nothing becomes
   *impossible* — this catches the deleted-file hole structurally and forces
   the deletion-handling design decision instead of leaving it implicit.
3. **Parser residue.** A grep-simple, over-approximating detector counts
   candidate sites (`import` / `export` / `require(` tokens at any depth) per
   file; if extraction produced fewer records than the detector saw candidates,
   the residue becomes `Coverage::Partial` with spans. Extraction misses are
   then **bounded by detector misses**, and the detector is small enough to
   audit and fuzz in isolation. This is the production-cheap, always-on version
   of a lexer↔oxc differential.

The resulting `SoundnessReport` is a **non-optional field** in the CLI JSON
contract and the napi return types: no consumer can obtain an affected set
without the accounting in hand.

## Trade-offs

- **Detector independence vs. correlation.** A raw-byte detector false-positives
  on `import` inside strings/comments → spurious `Partial` verdicts → ⊤ taint →
  pruning loss. Reusing the lexer's string/comment skipping removes those false
  positives but *correlates* the detector with the lexer's failure modes (the
  desync sources: brace depth, regex-vs-division). Middle ground to explore:
  share string/comment skipping (simple, fuzzable) but no brace/regex logic.
- **Warm-path plumbing.** On the cached path, records come from `CachedFileFact`
  (LMDB), not the parser. The identities must hold across cold and warm —
  which pulls deserialization into the checked surface and forces persisted
  deopts/counts in the store schema.
- **API break, test churn.** Everything constructing `ImportGraph` directly —
  notably tests — must migrate to the finalizer or a `#[cfg(test)]` constructor,
  which then becomes a soundness backdoor to police.
- **Failure policy in release.** A `ConservationError` hard-failing in
  production would turn a soll bug into a user outage. Likely policy: hard
  error in debug/CI, global-deopt-plus-warning in release (select everything,
  say why). Needs an explicit decision.
- Bookkeeping cost is O(records) — negligible against parsing.

## Gaps (what this does not catch)

- **Edges without syntax.** Conservation covers syntactic records only.
  Ambient `.d.ts` merging, implicit globals, config-wired setup files have no
  record to conserve; the detector sees nothing. This residual class needs the
  inventory in the aggregate brief.
- **Deletion handling correctness.** Identity 2 forces deleted files to be
  *classified*, not handled *correctly*. Whether the handler consults the
  previous graph, reverse-resolves specifiers, or conservatively selects all
  ex-dependents is its own design problem (and determines cold/warm
  equivalence).
- **Per-language detectors.** `import`/`export`/`require(` covers TS/JS. Rust
  (`include!`, proc-macro-generated `use`), Kotlin, and PHP need their own
  over-approximators — and proc-macro-generated imports are fundamentally
  invisible to *any* syntactic detector (must be covered by verdicts/⊤ via
  the existing macro-use collector instead).

## Enforcement

Rule IDs feed the traceability matrix; rungs are defined in the enforcement
ladder in [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md).

| ID | Rule | Enforcement |
|----|------|-------------|
| SF-1 | No public constructors on `ImportGraph`/`AffectedSet` | Rung 2 (visibility); rung 3 trybuild: `construct_import_graph_directly.rs` expects E0423; rung 4 public-API snapshot |
| SF-2 | Every output path (cli, cli_inspect, napi, jni, watch) crosses a finalizer | Rung 1 (crate topology) + rung 2 (no alternative API exists); rung 6 belt: output crates/modules may not import construction internals |
| SF-3 | Conservation identities hold on cold *and* warm paths | Rung 7 (property tests including cache round-trip — warm-path records come from `CachedFileFact`) |
| SF-4 | The `#[cfg(test)]` constructor is used only in the sanctioned test-helper module | Rung 8 (xtask allowlist check — the backdoor is policed, not trusted) |
| SF-5 | The residue detector shares only string/comment skipping with the lexer — no brace/regex logic | Rung 6 (rust_arkitect: detector module dependency allowlist — the correlation boundary is structural, not reviewed) |
| SF-6 | `SoundnessReport` is non-optional in CLI/napi output | Rung 7 (JSON contract tests); rung 8 (adapter contract tests at the FFI edge) |
| SF-7 | The detector is fuzzed and differentially tested vs oxc | Rung 8 (CI fuzz lane; lane costed in the aggregate brief) |

SF-5 deserves emphasis: the detector-independence trade-off discussed above
(independent-and-dumber vs. integrated-and-correlated) becomes an *enforced*
boundary — whichever sharing level brainstorming picks, rust_arkitect pins it
so later refactors can't silently correlate the detector with the lexer's
desync sources.

## Open questions for brainstorming

1. Deletion mechanism: previous-graph consult (needs graph-at-base from cache),
   reverse specifier resolution ("which existing edges *would have* resolved to
   this path?"), or conservative select-all-ex-dependents? What does each imply
   for cold/warm equivalence?
2. Detector scope per language, and where does it run — inside the lexer pass
   (shared skipping) or as an independent byte scan?
3. Exact `ConservationError` policy per environment (debug, CI, release).
4. How do the identities interact with watch mode's incremental updates —
   is finalize re-run per batch, and is the check incremental?
5. Does `soll inspect` (single-file path, `cli_inspect`) go through the same
   finalizer or get a scoped variant?

## Related briefs

- Tokens the identities reconcile: [soundness-deopt-tokens.md](soundness-deopt-tokens.md)
- Verdicts the residue detector feeds: [soundness-verdict-types.md](soundness-verdict-types.md)
- What unaccounted things turn into: [soundness-top-node.md](soundness-top-node.md)
