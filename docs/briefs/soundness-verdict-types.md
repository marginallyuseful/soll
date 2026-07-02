# Brief — Closed-World Verdict Types (`Coverage`)

> Brainstorming input. Part of the soundness-by-construction family; see
> [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md) for the
> cross-measure review.

## Why this exists

Analysis outputs today suffer boolean/Option blindness: an empty result means
both "there is genuinely nothing here" and "I saw something I couldn't handle."
Verified instances:

- `ReactLazyCollector` and `DynamicRequireCollector`
  (`crates/facts/src/custom/`) capture only string-literal specifiers;
  `import(someVar)` / `require(varName)` produce *no record and no diagnostic*
  — the `_diagnostics` parameter is unused.
- `ParsedFile` and `FileFact` carry no completeness claim at all. A file whose
  parse desynced and a file with zero imports look identical downstream.

The concept doc mandates "expand + explain" on ambiguity, but the types make
silence the path of least resistance.

## Suggested mechanism

A mandatory closed-world verdict on every analysis output, with **no `Default`
impl** so construction sites are forced to choose:

```rust
pub enum Coverage {
    /// "I claim I extracted every syntactic import/export edge in this file."
    Complete,
    /// "I saw constructs I could not handle — here is each one."
    Partial(NonEmpty<Deopt>),
    /// "Treat this file as anything-goes."
    Opaque(Deopt),
}
```

- Carried on `ParsedFile`, `FileFact`, `CollectorOutput`, and graph nodes.
- **Merge semantics are a lattice meet**: file-level coverage = meet of the
  parser's verdict and every collector's verdict for that file
  (`Complete > Partial > Opaque`; merging `Partial`s unions their deopts).
- Downstream teeth: `Partial`/`Opaque` nodes receive conservative treatment
  (⊤ edges, see [soundness-top-node.md](soundness-top-node.md)) and appear in
  the `SoundnessReport`.
- `Coverage` must be **explicitly scoped as a syntactic claim**: "every
  import/export with a syntactic anchor was extracted" — *not* semantic
  completeness (ambient declaration merging has no syntax to claim coverage
  over; see Gaps).

## Trade-offs

- **Store schema ripple.** `CachedFileFact` gains the verdict → cache version
  bump, pack-format change, migration or cold-rebuild on upgrade.
- **Verdicts are relative to the analyzer version.** A fact cached as
  `Complete` under collector-set v1 is *not* `Complete` under v2 (a new
  collector would extract more). Cache keys must fingerprint the parser +
  collector set, or stale `Complete` claims become lies served from cache.
  This is the sharpest interplay gap — see the aggregate brief.
- **Ergonomic pressure toward reflexive `Complete`.** Forcing a choice does not
  force the *right* choice; the cheapest keystroke is `Complete`. Mitigation:
  the parser residue detector
  ([soundness-sealed-finalization.md](soundness-sealed-finalization.md))
  cross-checks parser `Complete` claims mechanically; collector claims remain
  trust-based unless oracle-checked.
- **Granularity.** One non-literal dynamic import makes the whole file
  `Partial` → whole-file ⊤ taint → pruning loss for all of that file's other
  edges. Intentional (conservative), but costs precision; span-scoped verdicts
  would be finer and much more complex.
- `NonEmpty` is a new dependency or a hand-rolled invariant type.

## Gaps (what this does not catch)

- **Lying `Complete`.** Nothing type-level prevents a wrong `Complete`. The
  verdict converts implicit silence into an explicit, checkable *claim* — the
  checking itself comes from other measures (residue detector, oracles,
  shadow validation).
- **Edges without syntax.** A parser can honestly claim `Complete` while the
  semantic dependency graph has more edges: ambient `.d.ts` merging, global
  types, side-effectful setup files wired by config rather than imports.
  Coverage cannot represent what has no syntactic anchor; this residual class
  must be inventoried in the aggregate brief.
- **Collector applicability blind spot.** A file the collector set never ran
  on (language gap, category filter) needs a verdict from *routing*, not from
  any collector — who claims coverage for unrouted files?

## Open questions for brainstorming

1. Verdict granularity: per-file only, or per-file with span-scoped deopt
   attachments that ⊤-taint at edge granularity?
2. Exact cache-key composition: content hash × parser version × collector-set
   fingerprint — how is the fingerprint computed (names? versions? config)?
3. Who assigns verdicts for files no parser/collector handles (unknown
   extensions currently silently out of graph)? Is "declared-ignored" a fourth
   variant or a seed-conservation concern?
4. Merge semantics when a collector is `FullAst` and oxc fails to parse but the
   lightweight lexer succeeded — whose verdict wins?
5. How do verdicts serialize into `soll inspect` / `affected --explain` output?

## Related briefs

- Deopt payloads inside `Partial`/`Opaque`: [soundness-deopt-tokens.md](soundness-deopt-tokens.md)
- Complete-claim checking for parsers: [soundness-sealed-finalization.md](soundness-sealed-finalization.md)
- Teeth for non-Complete verdicts: [soundness-top-node.md](soundness-top-node.md)
