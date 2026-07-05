# Design — Runner Oracles & Config Polarity: Never Silently Unsound

> Approved design from the brainstorm of
> [docs/briefs/soundness-oracles-config-polarity.md](../../briefs/soundness-oracles-config-polarity.md).
> Part of the soundness-by-construction family; cross-measure review in
> [soundness-aggregate-guarantees.md](../../briefs/soundness-aggregate-guarantees.md).
> Binding interface constraints inherited from the approved
> [sealed-finalization design](2026-07-02-sealed-finalization-design.md) (SF),
> [deopt-tokens design](2026-07-02-deopt-tokens-design.md) (DT),
> [coverage-verdicts design](2026-07-05-verdict-types-design.md) (VT),
> [top-node design](2026-07-05-top-node-design.md) (TN), and
> [polarity-reducers design](2026-07-05-polarity-reducers-design.md) (PR).
> **This spec takes the deliberate breaking change SF scheduled**: the
> `SoundnessMode` value set is revised (see § The mode model).

## Scope

This design covers the two failure classes Rust types cannot reach:

1. **Semantic fidelity to external tools** — soll's claim to match runner
   semantics is checked by asking the runner (classification oracles),
   with a fixture matrix built per pattern-class so bugs like the live
   vitest one (`Button.test.tsx` unclassified under soll's wrong
   `DEFAULT_INCLUDE`) are caught by construction, not luck.
2. **Config-induced silent underselection** — provision defaults derive
   mechanically from declared polarity classes, and any configuration
   whose effect is "soll may miss affected files" stamps the output
   `unsound` — visibly, in every payload, on every path.

It also settles the waiver debate SF deferred here, replacing waivers
with a two-axis honesty model.

Out of scope (see Non-goals): selection-correctness oracles (shadow
validation's territory), forcing adapter behavior beyond the FFI,
config-edge precision.

## The mode model (the SF-scheduled debate, settled)

SF's binary `sound | degraded` conflated two different consumer
questions. This design splits them into orthogonal axes:

```jsonc
"soundness": {
  // Axis 1 — integrity: "can I trust that nothing affected was missed?"
  // THE bit consumers act on. Binary. No third value.
  "mode": "sound" | "unsound",
  // non-empty iff unsound — every cause names its provision + evidence
  "unsoundCauses": [
    { "provision": "analysis.bundler", "anchor": "vite.config.ts",
      "source": "default",              // "default" | "explicit"
      "config": "soll.toml" }
  ],

  // Axis 2 — precision: HOW conservative the selection was. Diagnostics,
  // not a safety gate. Absorbs what SF called `degraded`.
  "expanded": true,                     // ⟺ ≥1 selection-widening deopt (SF property 5, relocated)
  "identities": { ... }, "seeds": { ... }, "deopts": [ ... ],
  "coverage": { ... }, "taint": { ... }, "prunes": { ... }
}
```

Consequences, stated sharply:

- **⊤ taint, airbag losses, conservation violations are all `sound`.**
  They over-select; the no-miss promise holds. What SF/TN/DT called
  `mode: degraded` becomes `expanded: true` plus the existing detail
  blocks. SF property 5 relocates verbatim (`expanded` ⟺ ≥1 widening
  deopt); TN decision 8 and DT decision 3 are re-pointed at `expanded`.
- **`unsound` is reachable only through configuration** — never through
  soll internals. Every internal failure path over-selects (SF's
  failure-direction rule). The invariant this buys:

  > **soll's output is never silently unsound.** `unsound` requires a
  > provision to be off while its anchor exists — whether off by default
  > or by explicit choice — and the cause is stamped in every payload.

- **The decision moves down the stack.** soll never gates, never exits
  nonzero, never refuses. It reports; each consumer applies policy
  (§ Consumer surfaces).

This is a breaking change to the report schema and the G7 adapter
contract (`degraded` disappears as a mode value). It is the change SF
explicitly invited; the SF/TN/DT specs get revision markers, and the
adapter contract tests are updated in the same change.

## Decisions

| # | Question | Decision |
|---|----------|----------|
| 1 | Waivers | **No waiver mechanism.** The two-axis model replaces it: disabling is plain config, the `unsound` stamp is automatic and unavoidable. No `unsound = true` confession flag — friction through visibility, not ceremony |
| 2 | Additive tool-provision defaults | **Stay opt-in** (`bundler`, `browser-test` default off) — soll does not spend analysis cost uninvited. The founding "shipping dark" bug is fixed by light instead: anchor detection always runs, and default-off + anchor present ⇒ `mode: unsound` with `source: "default"` |
| 3 | Anchor detection | Cheap file-presence checks (`vite.config.*`, `webpack.config.*`, `playwright.config.*`), independent of the analysis they gate. Each anchor claim ("no anchor ⇒ this tool induces no edges") is a registered, argued document — the stamp's soundness rests on it |
| 4 | Default derivation | **Mechanical, from declared provision class** (§ Config polarity). `default_true` hand-wiring on provision fields dies. Classes: additive-core (on; off + anchor ⇒ unsound), additive-tool (off; off + anchor ⇒ unsound), subtractive (off, unless containment exception). Core-vs-tool is a declared judgment (cheap/broadly-applicable vs costly/tool-specific); the *consequences* of the declaration are mechanical |
| 5 | Subtractive exceptions | **Registered containment exceptions**: a subtractive provision may default on iff its underselection risk is contained by named, enforced mechanisms. `barrels` qualifies (TN-2 structural taint exemption + PR-7 shadow differential + PR-5 gated keys); `rust_test_filters` does not (stays off, unchanged today) |
| 6 | Oracle placement | **Conformance layer in `crates/integration-tests`**, spawning real runners from a pinned fixtures package. The rung-2 half: a closed `SupportedRunner` enum whose `oracle()` is an exhaustive match — a new runner variant without an oracle does not compile. The rung-8 half: xtask maps every runner-classification collector to a `SupportedRunner` variant |
| 7 | Oracle cadence | **Fixtures per-PR** (hermetic, runner versions pinned in the fixtures package), **OSS repos nightly** (`check-repo` lane). Runner version bumps arrive as PRs; an oracle failure blocks the bump PR, never main — semantic drift is investigated at the boundary |
| 8 | Fixture coverage (OC-6) | **Pattern-class manifest per runner**: extensions (`js/ts/jsx/tsx/cjs/mjs/cts/mts`), name styles (`.test.`/`.spec.`), directory conventions (`__tests__/`), in-source tests (vitest), custom include/exclude, workspace projects. xtask asserts every manifest class has ≥1 fixture. The vitest `.tsx` bug class is caught by the matrix's construction |
| 9 | Dead disables | `soll diagnose` reports disables whose anchor no longer exists ("`analysis.browser-test` is off but no playwright config exists — this setting is dead, remove it"). No expiry timers; recommendations, not nags |
| 10 | Resolution oracle | The tsc oracle (done plan `06-tsc-oracle`) revives as a **CI-scoped resolution differential** in the same harness family, sampled over fixtures — second oracle class, deliberately small |

## Config polarity

```rust
/// Declared per provision, exhaustively. A new provision without a
/// class does not compile (OC-2); its default and its unsound-stamp
/// rule derive from the class, never from hand-wiring.
///
/// Two dimensions, deliberately decoupled: the DEFAULT comes from the
/// core/tool judgment (cost + breadth); the STAMP comes from anchors.
/// Conflating them would either stamp absurdly (tsconfig-paths "unsound"
/// in a pure-Rust repo) or flip core resolution off by default.
pub enum ProvisionClass {
    /// Cheap, broadly applicable edge-adders (resolve.*). Default ON.
    /// Off + anchor present ⇒ unsound (explicit off is the only way,
    /// since the default is on).
    AdditiveCore { anchors: Anchors },
    /// Costly, tool-specific edge-adders (analysis.bundler,
    /// browser-test). Default OFF (decision 2). Off + anchor present ⇒
    /// unsound, whether off by default or explicitly.
    AdditiveTool { anchors: Anchors },
    /// Selection-shrinkers (analysis.barrels, rust-test-filters).
    /// Default OFF unless a registered containment exception
    /// (decision 5). Never contributes to unsound — off means
    /// over-selection, which is sound.
    Subtractive { exception: Option<ContainmentException> },
}

pub enum Anchors {
    /// Any source file at all (resolve.file-relative).
    AnySource,
    /// Presence of any matching file activates the stamp.
    Files(&'static [&'static str]),   // e.g. ["tsconfig*.json"], ["vite.config.*"]
}

/// Why a subtractive provision may default on. Reviewed like TN's
/// scope narrowings: named mechanisms, linked argument doc.
pub struct ContainmentException {
    pub contained_by: &'static [&'static str],  // ["TN-2", "PR-7", "PR-5"]
    pub argument: &'static str,                  // docs/soundness/containment/barrels.md
}
```

Derived defaults after this measure (behavior deltas from today marked):

| Provision | Class | Anchors | Default | Delta |
|-----------|-------|---------|---------|-------|
| `resolve.file-relative` | AdditiveCore | AnySource | on | none |
| `resolve.tsconfig-paths` | AdditiveCore | `tsconfig*.json` | on | none |
| `resolve.workspaces` | AdditiveCore | workspace manifests (`pnpm-workspace.yaml`, `package.json`, …) | on | none |
| `resolve.package-manager` | AdditiveCore | lockfiles | on | none |
| `resolve.package-imports` | AdditiveCore | `package.json` | on | none |
| `analysis.bundler` | AdditiveTool | `vite.config.*`, `webpack.config.*` | off | none — but off+anchor now stamps unsound |
| `analysis.browser-test` | AdditiveTool | `playwright.config.*` | off | none — same stamp |
| `analysis.barrels` | Subtractive + exception(TN-2, PR-7, PR-5) | — | on | none — now justified, not hand-wired |
| `analysis.rust-test-filters` | Subtractive, no exception | — | off | none |

Anchored cores stamp only when their anchor exists: `tsconfig-paths =
false` in a pure-Rust repo is sound (nothing to miss) and stamps
nothing; the same line in a TS repo with a `tsconfig.json` stamps
unsound. Anchor globs err wide (OC-8's arguments own the residual).

No user-visible default flips — the measure's teeth are the stamp and
the death of hand-wired defaults, not behavior churn. `soll config
--effective` prints every provision with its class, derived default,
current value, source (`default`/`soll.toml`/`--enable`), and anchor
status, so "why is my output unsound" is one command away.

The provision-state audit (`ProvisionAudit`) is computed at config load
and passed into the seal as plain data (the SF `SeedFilters` pattern);
mode derivation inside `finalize/` consumes it. Nothing outside the seal
can suppress a stamp.

## Runner oracles

```rust
// crates/integration-tests/src/oracles/
pub enum SupportedRunner { Vitest, Jest, Bun, Playwright }

impl SupportedRunner {
    /// Exhaustive match — adding a runner without an oracle is a
    /// compile error (OC-1's rung-2 half).
    pub fn oracle(&self) -> Box<dyn RunnerOracle>;
}

pub trait RunnerOracle {
    /// Ask the runner itself: vitest --list, jest --listTests, etc.
    /// Returns the runner's own enumeration of test files.
    fn enumerate(&self, fixture_root: &Path) -> Result<BTreeSet<String>, OracleError>;
}
```

The harness, per fixture in the pattern-class matrix:

```
soll classification (test files per runner)   ==   oracle enumeration
```

Exact equality required. Divergences are not waivable inline; a
divergence either fixes soll's classification (the expected case — this
is the lane that would have caught `DEFAULT_INCLUDE` missing `.tsx`) or
lands in a per-fixture allowlist entry with a linked issue (for genuine
runner bugs), which the xtask manifest check counts and reports.

Fixtures live in a dedicated `packages/oracle-fixtures` workspace
package pinning exact runner versions in `devDependencies` — hermetic
per-PR runs, no network, no global installs. The nightly lane re-runs
the same oracles over the pinned OSS repos (`RepoFixture` convention in
`crates/integration-tests`).

## Consumer surfaces (the decision, moved down the stack)

| Layer | Behavior |
|-------|----------|
| `soll` CLI | `mode` + `unsoundCauses` in every pipeline payload (`Sealed<T>`, SF-6). One stderr courtesy line when unsound: `⚠ unsound: vite.config.ts present but analysis.bundler is off (default) — enable [analysis] bundler`. Exit code 0 always; opt-in `--fail-unsound` flips to nonzero for CI hardliners |
| napi / jni | Echo `mode` + `unsoundCauses` verbatim (G7 contract tests, updated for the new value set) |
| JS runner packages | Policy option `onUnsound: "warn" \| "proceed" \| "run-all" \| "fail"`, default **`warn`** — respect the user's explicit choice, keep it loud. (`run-all` exists for belt-and-suspenders CI; making it the default would silently cancel the perf the user disabled the provision *for*) |
| `check-repo` baselines | `mode` and `expanded` are baselined per repo (SF-9 pattern): a mode flip in either direction fails the snapshot until reviewed |
| `soll diagnose` | Unsound causes with remediation (enable cost estimate where known), dead-disable detection (decision 9), oracle allowlist inventory |

## Enforcement

| ID | Rule | Enforcement |
|----|------|-------------|
| OC-1 | Every `SupportedRunner` has an oracle; every runner-classification collector maps to a `SupportedRunner` | Rung 2 (exhaustive `oracle()` match); rung 8 (xtask: collector-registry ↔ runner-enum map) |
| OC-2 | Provision defaults + stamp rules derive from declared `ProvisionClass`; no hand-wired provision defaults | Rung 2 (exhaustive class declaration); rung 7 (per-provision test: default == class-derived); rung 8 (xtask: no `default_true` on provision fields) |
| OC-3 | Provision off with matching anchor (or universal off) ⇒ `mode: unsound` + cause stamped; stamp underivable outside the seal | Rung 2 (`ProvisionAudit` consumed only in `finalize/`); rung 7 (config × report contract tests, both `source` values) |
| OC-4 | Oracles run per-PR on fixtures, nightly on pinned OSS repos; runner versions pinned; bumps blocked on oracle pass | Rung 8 (CI lanes + pinned fixtures package) |
| OC-5 | Adapters propagate `mode` + `unsoundCauses` across the FFI; JS packages expose `onUnsound` | Rung 8 (JS contract test per adapter package) — closes G7 |
| OC-6 | The fixture matrix covers every pattern-class per runner | Rung 8 (xtask: manifest ↔ class list; each class ≥1 fixture) |
| OC-7 | Subtractive default-on requires a registered `ContainmentException` with named mechanisms + argument doc | Rung 2 (exception is part of the class declaration); rung 8 (xtask: argument docs exist; exception snapshot) |
| OC-8 | Anchor claims are registered argument docs | Rung 8 (xtask: every `AdditiveAnchored` lists anchors with an existing doc under `docs/soundness/anchors/`) |

## Testing strategy

**The founding fixture:** a vitest fixture containing `Button.test.tsx`
with no explicit `include`. Fails against today's `DEFAULT_INCLUDE`;
passes after migration step 1. The bug that motivated the brief becomes
the regression test that guards its fix.

**Unit/property** (`crates/core`, `crates/graph`):

1. Per-provision: derived default == class rule (OC-2), all provisions.
2. Mode derivation: `unsound` ⟺ audit contains an additive provision
   that is off while its anchor matches (`AnySource` or file present);
   `source` correctly distinguishes default vs explicit; subtractive
   states never contribute; anchored-core off without anchor is sound.
3. `expanded` ⟺ ≥1 widening deopt (SF property 5 relocated, unchanged
   semantics).
4. Anchor matcher: glob set per provision, including dotted variants
   (`vite.config.mts` etc.).

**Contract** (`crates/cli`, adapter packages): payload shape with new
`mode` values + `unsoundCauses` on every pipeline command; stderr line
snapshot; `--fail-unsound` exit code; JS `onUnsound` policy behaviors
(all four) per adapter package; napi/jni echo tests (G7).

**Oracle harness** (`crates/integration-tests` + `packages/oracle-fixtures`):
per pattern-class fixtures for vitest + jest first (the two with list
CLIs and documented default globs), bun + playwright following; the
manifest check (OC-6); allowlist accounting; nightly OSS wiring.

**Config UX:** `soll config --effective` snapshot test; dead-disable
diagnose fixture (playwright config removed, disable present).

## Migration steps

Each verifiable alone:

1. **Fix the live vitest bug**: `DEFAULT_INCLUDE` →
   `**/*.{test,spec}.?(c|m)[jt]s?(x)` semantics (and audit jest/bun
   defaults against their runners' documented globs the same way) +
   founding fixture. Ships first — it is a real underselection today,
   independent of everything else.
2. `ProvisionClass` + exhaustive declarations + derived defaults +
   `ContainmentException` for barrels (+ argument doc) + kill hand-wired
   defaults + `soll config --effective` (OC-2, OC-7).
3. Anchor registry + `ProvisionAudit` at config load + mode revaluation
   in `finalize/` (`sound | unsound`, `unsoundCauses`, `expanded`) +
   SF/TN/DT revision markers + CLI stderr + `--fail-unsound` (OC-3).
4. G7 contract updates: napi/jni echo, JS `onUnsound` hooks + per-package
   contract tests (OC-5).
5. Oracle conformance layer + vitest/jest oracles + `packages/oracle-fixtures`
   + pattern-class manifest + xtask checks + per-PR lane (OC-1, OC-4,
   OC-6).
6. Bun/playwright oracles + nightly OSS lane + tsc resolution
   differential revival (decision 10) + diagnose dead-disable detection.

**Dependencies, stated:** step 3 needs SF's seal + report plumbing
(mode derivation lives there); steps 1–2 and 5 are independent of every
sibling and can land first; step 4 rides SF-6/G7 suites. Nothing waits
on VT/TN/PR — but the `expanded` field's detail blocks fill in as those
land.

## Non-goals (explicit)

- **No selection-correctness oracles.** Runner-list oracles verify
  *which files are tests*, not that the affected-set math chose the
  right ones — that is shadow validation's job.
- **No adapter behavior enforcement.** JS consumers can ignore
  `onUnsound` and post-filter as they like; the contract tests verify
  propagation, not downstream obedience. Recorded as the aggregate's FFI
  residual.
- **No config-edge precision.** A `vite.config.ts` change still affects
  everything it governs — blanket-conservative, sound, coarse; precision
  there is future work.
- **No waiver expiry / nagging.** Dead-disable detection recommends;
  it never blocks.
- **No third mode value.** `unsound` is the complete answer to the
  waiver debate; integrity stays binary.

## Known limits (explicit)

- **Oracles are sampled checks, not proofs.** The pattern-class matrix
  makes the sampling systematic, not complete; a semantics class missing
  from the manifest is a blind spot until added. The manifest is the
  reviewed, growable artifact.
- **Anchor claims are trusted-base entries.** "No vite config ⇒ no
  vite-induced edges" is an argued assumption (registered per OC-8),
  not a verified fact — a tool configured through package.json fields
  alone would evade its anchor. Anchor glob sets err wide.
- **Runner version drift is permanent maintenance.** The pinned matrix
  + bump-PR policy contains it at the boundary; it does not eliminate
  it.
- **A runner without a list interface cannot be oracle-checked.** The
  oracle contract requires the runner to enumerate its own tests
  (`--list`, `--listTests`, or a listing reporter shim). A runner
  offering none stays outside `SupportedRunner`, and its classification
  remains trust-based — documented per runner rather than silently
  assumed (bun's listing support is verified in migration step 6 before
  its oracle is claimed).
- **Visibility ≠ enablement.** Default-off anchored provisions stamp
  `unsound` but users must still act; a team that ignores the stamp
  forever runs unsound forever — deliberately their call, per the
  down-the-stack philosophy.
- **`expanded` loses its dedicated mode value.** Consumers that gated on
  `degraded` must read `expanded` after this change — a one-time,
  documented migration in the adapter changelogs.

## Interactions with sibling briefs

- **Sealed finalization (SF):** takes the invited breaking change — mode
  revalued, property 5 relocated to `expanded`, `ProvisionAudit` joins
  `SeedFilters` as plain-data seal input; SF-9 baselines cover both
  axes. SF's "no waiver mechanism" stands — this design *removes* the
  waiver concept rather than reviving it.
- **Deopt tokens (DT):** airbag wording re-points (`degraded` →
  `expanded`); unsound causes are not deopts (they don't widen; they
  confess narrowing) and stay a separate report field, keeping the
  vocabularies distinct — same separation PR drew for prune accounting.
- **Top node (TN):** taint firing sets `expanded`, never `unsound`; TN's
  decision 8 re-points with no semantic change.
- **Verdict types (VT):** VT-6 deferred "derived `Complete` claims are
  oracle-sampled" to OC-4. Precisely scoped: OC-4 is the *lane*, hosting
  three oracle classes — (a) classification oracles (fully designed
  here), (b) the resolution differential (decision 10), and (c)
  extraction-completeness sampling, whose lane slot this spec reserves
  but whose checker is owned by the offline differential/fuzz effort SF
  pointed to. Classification oracles do *not* verify extraction
  completeness; claiming otherwise would overstate VT-6's closure.
- **Polarity reducers (PR):** config polarity is the declared-data twin
  of PR's capability polarity; `barrels`' containment exception cites
  PR-7/PR-5 by rule ID; `NEXTEST_FILTER` value correctness lands in this
  design's oracle scope when the rust-test oracle joins the matrix.
- **Aggregate:** T6 ("explicit user waivers") rewrites to "explicit or
  default-visible provision disables — never silent" (the row shrinks:
  no waiver machinery to trust); G7 closes via OC-5; the claim-ladder P4
  statement becomes: *"test classification is checked against the runner
  itself; defaults derive mechanically from declared polarity; soundness
  state is never silent — `unsound` is reachable only through visible
  configuration, never through soll internals."*
