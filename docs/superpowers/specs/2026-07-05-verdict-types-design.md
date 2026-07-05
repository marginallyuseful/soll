# Design — Coverage Verdicts: Derived, Closed-World Completeness Claims

> Approved design from the brainstorm of
> [docs/briefs/soundness-verdict-types.md](../../briefs/soundness-verdict-types.md).
> Part of the soundness-by-construction family; cross-measure review in
> [soundness-aggregate-guarantees.md](../../briefs/soundness-aggregate-guarantees.md).
> Binding interface constraints inherited from the approved
> [sealed-finalization design](2026-07-02-sealed-finalization-design.md) (SF)
> and [deopt-tokens design](2026-07-02-deopt-tokens-design.md) (DT).

## Scope

This design defines the **claim layer** of soundness accounting: a
mandatory per-file `Coverage` verdict that distinguishes "analyzed and
empty" from "never looked" and "couldn't handle," how that verdict is
computed, cached, and surfaced.

In scope:

- The `Coverage` type, its four classes, and its single construction path.
- Derivation from DT's per-file `DeoptSink` evidence — no site ever
  declares a verdict.
- The analyzer fingerprint that keeps cached verdicts honest across soll
  upgrades (closes aggregate gap G2).
- Persistence (facts cache, graph cache) and the cold ≡ warm guarantee.
- Surfacing in `SoundnessReport`, `soll inspect`, and
  `affected --explain`.

Out of scope (deliberate, see Non-goals):

- **Conservative treatment.** `Partial`/`Opaque` verdicts do not change
  affected-set math here. The ⊤ node consumes them later
  ([soundness-top-node.md](../../briefs/soundness-top-node.md)). This
  spec defines the interface TN reads.
- **Runtime lie detection.** A derived `Complete` is trusted at runtime,
  consistent with SF's descoping of identity 3 (parser residue). Checking
  lives offline: CI fuzz/differential lanes and OC's oracle sampling.

## Context that shaped this design

The brief predates the two approved sibling specs, and both change its
premises:

- **SF descoped the residue detector** (identity 3; SF-5/SF-7 dropped).
  The brief's VT-5 ("parser `Complete` claims are residue-checked")
  referenced a mechanism that no longer exists. Parser correctness is
  trusted-base T1/T2, contained offline. VT-5 is dropped accordingly.
- **DT built the evidence stream this design summarizes.** Every analysis
  bail is recorded via `ctx.deopt(reason, span)` into a per-file
  `DeoptSink`, and framework-owned obligation detectors auto-deopt every
  unclaimed opaque construct. The brief's founding examples
  (`ReactLazyCollector` / `DynamicRequireCollector` silence on
  non-literal specifiers) are already closed by DT — by the time a file's
  analysis finishes, its sink contains exactly the evidence a verdict
  would summarize.
- Therefore the brief's central mechanism — explicit verdict arguments on
  every constructor, forced by a missing `Default` — would create a
  *second* source of truth that can contradict the first:

  ```rust
  ctx.deopt(DynamicImportNonLiteral, span);   // sink: 1 deopt recorded
  FileFact::new(…, Coverage::Complete, …)      // declared: "complete" — a lie that compiles
  ```

  This design inverts the brief: **verdicts are derived from the sink,
  never declared.** The contradiction above becomes unrepresentable, and
  the reflexive-`Complete` ergonomic hazard the brief worried about
  disappears — the lazy path (do nothing) yields a framework-computed
  verdict, and forgetting to handle an opaque construct auto-deopts into
  `Partial` via DT's obligations.

## Decisions

| # | Question | Decision |
|---|----------|----------|
| 1 | Declared vs derived verdicts | **Derived.** One function, `derive_coverage`, computes the verdict from routing outcome + the file's fact-phase deopts. Analysis sites cannot express a verdict at all |
| 2 | Teeth in this measure | **None.** Verdicts are recorded, persisted, and surfaced; ⊤-tainting is TN's job. Mode derivation is untouched (SF property 5: `degraded` ⟺ ≥1 selection-widening deopt; pre-TN, coverage deopts do not widen) |
| 3 | Verdict for unanalyzed files | **Fourth class: `Inert`.** "No analyzer claims this file type produces import edges." A leaf: can be affected, declares no outgoing edges. Distinct from `Complete` (analyzed, empty) and from `Opaque` (would ⊤-taint every `.png` under TN). The universe is discovery's output — by default all git-tracked files (`DiscoveryOptions.extensions: None`, no filtering), so asset files get `Inert` nodes. When a discovery filter or exclude *is* configured, undiscovered paths are not VT's concern: a *changed* undiscovered path is SF seed conservation (`DeclaredIgnored` for declared filters, `Deopt` → ⊤ otherwise), which settles the brief's open question 3 |
| 4 | Verdict granularity | **Per-file verdict, span-scoped evidence.** The class describes the file; each `DeoptEntry` carries exact span/line. TN can taint at edge granularity later by reading spans — no span-scoped verdict machinery now |
| 5 | `Partial` vs `Opaque` boundary | **Deopt impact classes.** `DeoptReason::coverage_impact()` (exhaustive match, like `tag()`) classifies every reason `Degrading` or `Opacifying`. Any opacifying deopt → `Opaque`; else any deopt → `Partial`. This settles the brief's lexer-vs-oxc question: an oxc AST failure after a successful lightweight lex is `Degrading` (`ast-unavailable`) → `Partial` keeping the lexed imports; a primary-extraction failure (`source-unreadable`, `parse-desync`) is `Opacifying` → `Opaque` |
| 6 | Coverage scope | **Fact-phase (extraction) only.** Resolution/graph-phase deopts (`UnresolvedSpecifier` etc.) never downgrade coverage — they are per-file deopts in SF's map and are reported independently; TN consumes both. Rationale: a verdict must be cacheable under the file's content hash; resolution outcomes depend on *other* files |
| 7 | Persistence of the verdict | **Derive-on-load, never persist the verdict itself.** DT-7 already persists fact-phase deopts in `CachedFileFact` and replays them on warm hits; coverage re-derives through the same single function. The graph cache persists one `AnalysisOrigin` bit per node (`Complete` and `Inert` are otherwise indistinguishable at zero deopts). Cold ≡ warm holds by construction — there is no stored verdict to diverge |
| 8 | Cache honesty across upgrades | **Build-time analyzer fingerprint, whole-store scope.** Each extraction-relevant crate self-hashes its source in its own build script; a downstream combiner folds them with grammar dependency versions and the store schema version into `ANALYZER_FINGERPRINT`. Manifest mismatch → full cold rebuild. Over-invalidates (a comment edit cold-starts the cache) but cannot be forgotten — a manually-bumped version constant is a convention, which is the failure mode this family exists to escape |
| 9 | `NonEmpty` dependency | **No.** `Partial`'s non-emptiness is an invariant of the single mint site (private constructors), checked by one unit test and the derivation property suite — not a new dependency or hand-rolled type |

## The type

Lives in `crates/soundness` (DT's crate), beside `DeoptReason` and
`DeoptSink`. A Rust `pub enum`'s variants are always publicly
constructible, so the closed-world guarantee requires an opaque struct
with a read-only view:

```rust
/// A per-file claim about syntactic extraction completeness.
/// Scope: "every import/export with a syntactic anchor was extracted."
/// NOT a semantic claim (ambient .d.ts merging, global types — aggregate
/// trusted-base row T5).
///
/// Closed-world: no Default, no public constructor. The only mint is
/// `derive_coverage` — analysis code cannot express a verdict, so it
/// cannot express a wrong one (VT-1).
pub struct Coverage {
    class: CoverageClass,
    /// Non-empty ⟺ class ∈ {Partial, Opaque}; invariant of the mint site.
    deopts: Vec<DeoptEntry>,
}

/// Fieldless, freely matchable classification. Copy. Carrying no payload,
/// it grants no construction power over `Coverage`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CoverageClass {
    /// All routed analyzers ran; zero fact-phase deopts. Empty means empty.
    Complete,
    /// Analyzers ran but recorded degrading deopts — each names what was
    /// missed and where.
    Partial,
    /// Primary extraction failed (≥1 opacifying deopt). Anything could be
    /// in this file.
    Opaque,
    /// No analyzer claims this file type. Leaf node: may be imported and
    /// affected, declares no outgoing edges.
    Inert,
}

impl Coverage {
    pub fn class(&self) -> CoverageClass;
    /// Evidence: empty for Complete/Inert, non-empty for Partial/Opaque.
    pub fn deopts(&self) -> &[DeoptEntry];
}

/// Serializable projection of DT's crate-private `Deopt`: the stable
/// kebab-case reason tag plus the mint-time-resolved location. This is
/// what caches, reports, and TN read; the token type stays private.
/// The tag is a validated string (mint-time it comes from
/// `DeoptReason::tag()`; load-time it is checked against the closed
/// taxonomy — see Impact classification).
pub struct DeoptEntry {
    tag: DeoptTag,                       // validated, resolvable in the taxonomy
    pub location: Option<SourceLocation>,
}

impl DeoptEntry {
    pub fn tag(&self) -> &str;
    /// Resolved via the taxonomy, not stored — one source of truth.
    pub fn impact(&self) -> CoverageImpact;
}
```

`FileFact` gains `pub coverage: Coverage` — non-optional, set by
`extract::extract_fact` (the framework), never by collectors. `ParsedFile`
and `CollectorOutput` are unchanged: they are *inputs* to derivation, and
DT already changed the collector calling convention once; no second churn.

## Derivation — the single mint

```rust
/// What routing decided for this file. Produced by the framework:
/// a file with a `FileFact` is `Analyzed`; a discovered file that no
/// parser or collector filter claims is `Unrouted`.
pub enum AnalysisOrigin { Analyzed, Unrouted }

/// The only constructor of `Coverage` in the workspace.
pub fn derive_coverage(origin: AnalysisOrigin, fact_deopts: &[DeoptEntry]) -> Coverage {
    match origin {
        AnalysisOrigin::Unrouted => Coverage::inert(),
        AnalysisOrigin::Analyzed => {
            if fact_deopts.iter().any(|d| d.impact() == CoverageImpact::Opacifying) {
                Coverage::opaque(fact_deopts)
            } else if !fact_deopts.is_empty() {
                Coverage::partial(fact_deopts)
            } else {
                Coverage::complete()
            }
        }
    }
}
```

Call sites — exactly two, both framework-owned:

1. **Fact phase** (`crates/facts/src/extract.rs`, end of the per-file
   rayon task, after DT's reconcile step): derive from the file's
   `DeoptSink` contents, store on the `FileFact`. Warm path: DT-7 replays
   persisted deopts into the sink on cache hit, then the same call runs —
   cold and warm literally share the code path.
2. **Graph build** (`crates/graph/src/base_build.rs`): discovered files
   *without* facts — the nodes SF identity 1b adds — get
   `derive_coverage(Unrouted, &[])` → `Inert`.

Every graph node therefore carries a verdict, total by construction:
`nodes-with-facts` get theirs from the fact, `nodes-without-facts` get
`Inert`, and identity 1b guarantees there is no third kind of node.

**Routed ⇒ fact exists (the `Inert` masquerade rule).** The split above
is sound only if a *routed* file can never end up factless: a `.ts` file
whose extraction crashed and produced nothing would silently derive
`Inert` — an extraction failure masquerading as a harmless leaf.
Therefore extraction must yield a `FileFact` for every routed file
unconditionally; on failure the fact is empty except for the opacifying
deopt (`source-unreadable` etc.), deriving `Opaque`. This is part of
VT-7's routing-totality rule and gets its own fixture.

The lattice-meet merge machinery the brief specified (parser verdict ⊓
collector verdicts, `Partial` union) collapses: all contributors write
into one sink, and derivation classifies the union. The meet's algebraic
properties survive as derivation properties (order-invariance,
opacifying dominance — see Testing).

### Impact classification

`DeoptReason` (DT's closed enum) gains one method, mirroring `tag()`:

```rust
pub enum CoverageImpact { Degrading, Opacifying }

impl DeoptReason {
    /// Exhaustive match — adding a variant without classifying its
    /// impact is a compile error.
    pub fn coverage_impact(&self) -> CoverageImpact;
}
```

Opacifying reasons are the "primary extraction failed" class:
`source-unreadable`, `parse-desync`, encoding failures. Everything
construct-shaped (`dynamic-import-non-literal`, `ast-unavailable`,
`macro-generated-code`, `unhandled-opaque-construct`, …) is `Degrading`.
Graph-phase reasons (`unresolved-specifier`, `internal-accounting-loss`)
are classified too (the match is exhaustive) but never reach derivation —
decision 6 holds **by construction**: fact-phase and graph-phase sinks
are separate objects (DT decision 2), and the only derivation call sites
are `extract.rs` (fact sink) and `base_build.rs` (no sink at all). No
runtime phase check exists because no code path can mix them.

`DeoptEntry::impact()` resolves the stored tag through the taxonomy
(`DeoptReason::impact_of_tag`). Under the analyzer fingerprint (below), a
cache written by a different taxonomy is never warm-loaded, so lookup is
total in practice. Defensively, an unresolvable tag classifies
`Opacifying` — the over-selection direction, never the silent one.

## Persistence and the analyzer fingerprint

### What is stored

Almost nothing new. `CachedFileFact` already gains persisted deopt
entries in DT-7; coverage re-derives from them on load (decision 7). The
graph cache (`GraphCacheFile`, SF decision 8) stores no verdicts either,
but it must store one **`AnalysisOrigin` bit per node**: at zero deopts,
`Complete` (analyzed) and `Inert` (unrouted) are indistinguishable, and
the graph-cache load path does not consult the facts store. Load-time
re-derivation runs `derive_coverage(origin_bit, persisted_deopts)` — the
same single mint serving cold, warm-facts, and warm-graph paths.

### The fingerprint (closes G2)

The staleness hazard: a fact cached as `Complete` under collector-set v1
is not `Complete` under v2 — a new collector would extract more, a new
parser routes previously-`Inert` extensions. Content hash alone cannot see
this.

```
cache validity today:   entry valid ⟺ content_hash matches
with this design:       store valid ⟺ manifest.analyzer_fingerprint == ANALYZER_FINGERPRINT
                        entry valid ⟺ store valid ∧ content_hash matches
```

`ANALYZER_FINGERPRINT: u64` is assembled from **per-crate self-hashes**:
each extraction-relevant crate (`crates/parser`, `crates/facts`,
`crates/soundness`) hashes its own `src/` tree in its own build script
(`cargo:rerun-if-changed` on its own files — no cross-crate path
fragility) and exposes `pub const SOURCE_HASH: u64`. The facts crate
combines them:

```rust
// crates/facts — the one combining site (VT-4's inventory). facts is
// the only crate that depends on parser + soundness + store together;
// store itself sits below facts and receives the value as plain data.
pub fn analyzer_fingerprint() -> u64 {
    xxh3(&[
        soll_parser::SOURCE_HASH,
        SOURCE_HASH,                    // facts' own build-script hash
        soll_soundness::SOURCE_HASH,
        GRAMMAR_VERSIONS_HASH,          // oxc, tree-sitter-* resolved versions
        soll_store::FACTS_SCHEMA_VERSION as u64,
    ])
}
```

The store's manifest API takes the fingerprint as a parameter
(`open(…, analyzer_fingerprint: u64)`); it is stored in the pack manifest; a mismatch at open time invalidates the
**whole facts store** (cold rebuild), and the graph cache with it. Scope
is whole-store rather than per-entry because analyzer changes are global
by nature and a single `u64` comparison at open is free.

Trade-off, accepted deliberately (decision 8): source-hashing
over-invalidates — a comment edit in `crates/facts` cold-starts every
user's cache on upgrade. The alternative (per-collector `VERSION`
constants) under-invalidates whenever a human forgets a bump, which is a
silent stale-`Complete` — the exact lie this measure exists to kill.
Over-invalidation is the sound direction and costs one cold run per
affected release.

Routing is covered transitively: the extension→parser map and collector
file filters live in the fingerprinted crates, so a routing change (which
would flip `Inert` verdicts) necessarily changes the fingerprint.

## Output contract

Per the SF-approved surfaces (`Sealed<T>`, report in every pipeline
payload):

- **`SoundnessReport`** gains a coverage summary:

  ```jsonc
  "coverage": {
    "complete": 1240,
    "partial": 3,
    "opaque": 1,
    "inert": 210,
    // remediation signal: what soll discovers but does not analyze.
    // (Paths excluded by configured discovery filters have no nodes and
    // are not counted; changed ones surface via SF seed accounting.)
    "inertByExtension": { ".png": 190, ".md": 120, ".css": 64, ".sql": 12 }
  }
  ```

- **`soll inspect <file>`**: every node in `data.nodes` carries
  `"coverage": "complete" | "partial" | "opaque" | "inert"`; the root
  file additionally reports its evidence:

  ```jsonc
  "coverage": {
    "class": "partial",
    "deopts": [
      { "tag": "dynamic-import-non-literal", "line": 42, "column": 3 }
    ]
  }
  ```

- **`affected --explain`**: file entries carry the same `coverage`
  string. No selection semantics change (decision 2); the field lets
  users see *today* which files will pin themselves into affected sets
  once TN lands.

Class strings are the lowercase class names; deopt tags are DT's
kebab-case taxonomy. All shapes are covered by the per-command JSON
contract tests SF-6 established.

## Enforcement

Rule IDs feed the aggregate traceability matrix; rungs per the
enforcement ladder in the aggregate brief. VT-1/VT-2 are *strengthened*
relative to the brief (construction is impossible outside the framework,
not merely explicit); VT-5 is dropped with SF identity 3.

| ID | Rule | Enforcement |
|----|------|-------------|
| VT-1 | `Coverage` has no `Default` and no public constructor; `derive_coverage` is the only mint | Rung 2 (private fields/constructors); rung 3 trybuild: `coverage_construct.rs` expects E0603 on struct-literal and helper-constructor access |
| VT-2 | `FileFact.coverage` and graph-node coverage are non-optional; only framework code assigns them | Rung 2 (signatures); rung 4 public-API snapshot blocks an `Option<Coverage>` or a public setter from sneaking in |
| VT-3 | Derivation is deterministic and order-invariant; opacifying dominance; `deopts non-empty ⟺ class ∈ {Partial, Opaque}`; `Analyzed + ∅ → Complete`; `Unrouted → Inert` | Rung 7 property tests over random deopt multisets and permutations |
| VT-4 | Facts/graph caches are valid only under the fingerprint that wrote them; fingerprint covers parser + facts source and grammar versions | Rung 7 (manifest-mismatch → cold-path unit test); rung 8 xtask: fingerprint input inventory snapshot — a new crate in the extraction path must be added to the build-script list or CI fails |
| VT-5 | *Dropped* — SF identity 3 descoped; parser `Complete` is trusted-base T1/T2, checked offline | — |
| VT-6 | Derived `Complete` claims are oracle-sampled | Rung 8 (OC-4 CI oracle lane, deferred to OC unchanged) |
| VT-7 | Routing totality: every discovered file derives exactly one verdict (`Analyzed` xor `Unrouted`; no node without coverage), and **routed ⇒ fact exists** — an extraction failure yields an `Opaque` fact, never a missing one (no `Inert` masquerade) | Rung 7 property test (mirrors SF's seed-totality property) + failure-path fixture; rides identity 1b's conservation check |

## Testing strategy

**Property tests** (`crates/soundness`, `crates/graph`):

1. Permuting deopt order never changes the derived class or evidence set.
2. Opacifying dominance: any opacifying entry → `Opaque`, regardless of
   how many degrading entries surround it.
3. Class/evidence coherence: `deopts().is_empty() ⟺ class ∈ {Complete,
   Inert}`.
4. Cold ≡ warm: derive → persist deopts → load → re-derive yields an
   identical verdict (extends SF property 1's identity-outcome equality
   to coverage).
5. Node totality: after any build (cold, warm, watch-delta), every node
   answers `coverage()` (VT-7).

**Fixtures** (`crates/facts`, one per class, per language where
applicable):

- Clean TS file with static imports → `Complete`.
- `import(someVar)` → `Partial`, evidence tag
  `dynamic-import-non-literal` with correct line/column (rides DT's
  founding-example fixture).
- Unreadable/desynced source → `Opaque` — asserting a `FileFact`
  *exists* with the opacifying deopt (the VT-7 masquerade fixture).
- `schema.sql` under default discovery (no extension filter — the CLI's
  actual configuration) → `Inert` node, counted in `inertByExtension`.
- The same file under a configured extension filter → no node, absent
  from coverage counts; when *changed*, classifies via SF seed
  accounting — fixture asserts it does not leak into `inert`.

**Contract tests**: coverage block present in every pipeline-command JSON
payload (extends SF-6 suites); `inspect` root-file evidence shape;
FFI adapters (napi/jni) echo the coverage summary (rides SF's G7 adapter
contract tests).

**Compile-fail**: trybuild `coverage_construct.rs` (VT-1).

**Fingerprint**: unit test — same inputs → same fingerprint, perturbed
source list → different; integration test — store written under
fingerprint A refuses warm path under fingerprint B and rebuilds.

## Migration steps

Each verifiable alone:

1. `crates/soundness`: `Coverage`/`CoverageClass`/`DeoptEntry`,
   `DeoptReason::coverage_impact()`, `derive_coverage`, property tests,
   trybuild (VT-1/VT-3).
2. Fact phase: derivation call in `extract.rs`, `FileFact.coverage`,
   class fixtures (VT-2).
3. Fingerprint: per-crate self-hash build scripts (`parser`, `facts`,
   `soundness`), the combiner in `facts`, manifest field +
   cold-rebuild-on-mismatch in `store` (VT-4). Coordinate with DT step 5
   so the `CachedFileFact` deopt persistence and the manifest change land
   as one schema bump.
4. Graph: node coverage accessor, `Inert` at `base_build` for factless
   nodes, per-node `AnalysisOrigin` bit in `GraphCacheFile` + load
   re-derivation, node-totality property (VT-7).
5. Output: report `coverage` summary, `inspect`/`explain` fields,
   contract tests, FFI echo (rides SF-6/G7 suites).
6. Enforcement closure: public-API snapshot update (VT-2), xtask
   fingerprint-inventory snapshot (VT-4).

**Dependencies, stated:** steps 1–2 need DT's `DeoptSink`/`DeoptReason`
landed (steps 1–3 of DT's migration); step 3 wants DT step 5 for the
shared schema bump; step 5 needs SF's `Sealed<T>`/report plumbing.
Nothing here waits on TN or OC.

## Non-goals (explicit)

- **No conservative treatment.** No BFS change, no mode change. ⊤ is TN's
  measure; this spec hands it `CoverageClass` + span-carrying evidence.
- **No runtime lie detection.** Derived `Complete` = "no deopt recorded,"
  trusted at runtime per SF's identity-3 descope. Offline containment:
  CI fuzz/differential lanes (shadow-validation effort), OC oracle
  sampling (VT-6).
- **No span-scoped verdicts.** Per-file class, span-scoped evidence
  (decision 4).
- **No semantic completeness claims.** Ambient declaration merging,
  global types, config-wired setup files remain trusted-base T5,
  inventoried in the aggregate brief.
- **No per-collector verdict surface.** `CollectorOutput` is unchanged;
  collectors contribute evidence (deopts), not claims.

## Known limits (explicit)

- **A derived `Complete` is only as honest as the deopt discipline.** A
  collector that silently skips without `ctx.deopt` yields a lying
  `Complete`. Containment is DT's obligations (known opaque classes
  auto-deopt — silence requires the construct class itself to be unknown)
  plus offline lanes. This is the same residual as the brief's declared
  variant, with strictly fewer failure modes (no declaration/evidence
  divergence).
- **Fingerprint over-invalidation.** Any source change in the
  fingerprinted crates cold-starts caches on upgrade. Accepted: the
  failure direction is a slow run, never a stale claim.
- **`Inert` hides imports in unanalyzed file types.** A discovered
  `.css` file with `@import "other.css"` is a leaf until soll extracts
  CSS imports. This is not silent: `inertByExtension` in every report is
  the standing inventory of what soll discovers but declines to analyze,
  and a routing change auto-invalidates via the fingerprint. Paths
  excluded by configured discovery filters are a separate, SF-owned
  class (seed conservation), not an `Inert` blind spot.
- **Coverage is extraction-scoped.** A file can be `Complete` and still
  have unresolved specifiers (resolution deopts). Consumers must read
  both; TN's taint rule will take the union. Conflating them here would
  make verdicts uncacheable (decision 6).

## Interactions with sibling briefs

- **Deopt tokens (DT):** derivation consumes the per-file sink; DT's
  obligations are the forcing function that replaced the brief's
  "no `Default`" scheme; `DeoptEntry` is the public projection of the
  private `Deopt`; DT-7's persisted deopts make decision 7 possible; the
  shared `CachedFileFact` schema bump is migration step 3. DT's
  anticipated "`Coverage::Partial` demands a `DeoptReceipt`" is
  *superseded* by something stronger: `Partial` cannot be constructed at
  all outside `derive_coverage`, receipt or not.
- **Sealed finalization (SF):** identity 1b (node totality) is what makes
  VT-7 provable; the report/`Sealed<T>` surfaces carry the coverage
  summary; the cold ≡ warm property suite extends to verdicts; mode
  derivation is untouched.
- **Top node (TN):** consumes `CoverageClass` + evidence spans. Sketch
  (TN's decision, not binding): `Opaque` → ⊤ edge; `Partial` with
  target-unknown tags → ⊤ (possibly scoped); `Complete`/`Inert` → no
  taint. `Inert` existing is what keeps TN's ⊤ from swallowing every
  asset file.
- **Oracles (OC):** VT-6 defers oracle sampling of derived `Complete`
  claims to OC-4 unchanged.
- **Aggregate:** trusted-base row T2 tightens from "`Complete` verdicts
  from collectors" to "the deopt discipline of analysis sites + the
  obligation detector inventory" — a smaller, framework-owned surface.
  G2 (stale verdicts from cache) closes via the fingerprint (VT-4).
