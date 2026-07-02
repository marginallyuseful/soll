# Brief — Runner Oracles & Config Polarity Defaults

> Brainstorming input. Part of the soundness-by-construction family; see
> [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md) for the
> cross-measure review.

## Why this exists

Two failure classes that no amount of Rust type discipline can reach:

1. **Semantic fidelity to external tools.** soll's vitest default include
   patterns (`crates/vitest-config/src/types.rs:14`) are
   `**/*.test.{js,ts,mjs,mts}` — but vitest's actual default is
   `**/*.{test,spec}.?(c|m)[jt]s?(x)`, which includes `.tsx`/`.jsx`/`.cjs`/
   `.cts`. Under soll's default, `Button.test.tsx` is not classified as a test:
   silent underselection in any React repo without an explicit `include`. The
   concept doc requires adapters to "follow the exact same semantics as the
   tool itself" — a claim about *someone else's* software, verifiable only by
   asking that software.
2. **Soundness features shipping dark.** `analysis.bundler` and
   `analysis.browser-test` default to `false` (`crates/core/src/config.rs`)
   while the out-of-band-config brief documents the gap they close as "a
   silent under-selection bug." A soundness fix behind an opt-in flag
   contradicts the guarantee: default-config users editing
   `playwright.config.ts` get an empty affected set today.

## Suggested mechanism

**Oracles as required trait methods.** The adapter/plugin contract grows a
mandatory conformance hook:

```rust
pub trait TestAdapter {
    /// Diff soll's test classification against the runner's own enumeration
    /// (vitest --list / jest --listTests) on the given fixture root.
    fn verify_classification(&self, fixture: &Path) -> OracleReport;
}
```

- An adapter without an oracle does not compile. CI runs oracle checks over
  fixtures and the pinned OSS repos (`RepoFixture` convention already exists in
  `crates/integration-tests`).
- Same pattern for resolution: revive the tsc oracle (plan `06-tsc-oracle`,
  done) as a CI-scoped resolution differential rather than a one-shot.

**Config polarity.** Provisions declare their polarity in the schema, and
defaults derive from polarity mechanically instead of per-field `default_true`
hand-wiring:

- **Additive (soundness) provisions** — those that only *add* edges/nodes
  (tsconfig-dep, vite/playwright config wiring, css-pipeline) — default **on**.
  Disabling one requires an explicit waiver in `soll.toml`
  (e.g. `unsound = true` on the section), and the `SoundnessReport` is stamped
  `waived: [...]` so the degradation is visible in every output.
- **Subtractive (precision) provisions** — those that shrink selection
  (barrels, rust-test-filter) — stay opt-in, each with a shadow/audit mode
  (see [soundness-polarity-reducers.md](soundness-polarity-reducers.md)).

## Trade-offs

- **Oracle cost & drift.** Spawning vitest/jest in CI is slow; runner versions
  change list-output formats; fixtures rot. Oracle results are pinned to a
  runner version matrix — that matrix is maintenance surface.
- **Additive-on-by-default costs everyone perf.** Running bundler analysis on
  repos without vite is waste. Mitigation to explore: **presence-gated
  defaults** — additive provisions default on *iff* their config anchor exists
  (`vite.config.*` present → bundler on). Gating is itself a soundness claim
  ("no vite config ⇒ no vite-induced edges") that must be argued and tested,
  but it's a far smaller claim than "user remembered to enable it."
- **Waiver friction.** Perf-sensitive monorepos may legitimately want
  provisions off; making them write `unsound = true` is deliberate friction.
  Acceptable — but the waiver needs good ergonomics (per-provision, with
  report stamping) or users will fork the config schema mentally.
- Existing `soll.toml` files change meaning when defaults flip — needs a
  migration note and a `soll config` diff view.

## Gaps (what this does not catch)

- **Oracles are sampled checks, not proofs.** A fixture gap is a blind spot;
  the vitest `.tsx` bug is only caught if some fixture contains a `.test.tsx`
  file. Fixture design should be adversarial (one fixture per pattern-class in
  the runner's matching semantics).
- **Classification ≠ selection.** Runner-list oracles verify *which files are
  tests*, not that the affected-set math selected the right ones. Selection
  correctness is shadow-validation territory.
- **The FFI boundary.** The `SoundnessReport` (including `waived`) reaches JS
  adapters as data; nothing in Rust forces an adapter to *act* on it. Adapter
  CI must assert the report is propagated into the adapter's own output
  (contract test per adapter) — see the aggregate brief.
- Config edges added by these provisions are blanket-conservative (any
  `vite.config.ts` change affects everything it governs) — sound but coarse;
  precision here is future work, not a gap in the guarantee.

## Enforcement

Rule IDs feed the traceability matrix; rungs are defined in the enforcement
ladder in [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md).

| ID | Rule | Enforcement |
|----|------|-------------|
| OC-1 | Adapters cannot exist without a classification oracle | Rung 2 (required trait method — no impl, no compile) |
| OC-2 | Provision defaults derive from declared polarity, mechanically | Rung 2 (polarity is an exhaustive-match `const fn` on the provision enum — a new provision without polarity doesn't compile); rung 7 (per-provision test: default == polarity-derived) |
| OC-3 | Disabling an additive provision requires a waiver; waivers stamp the report | Rung 7 (config deserialization tests + report contract test asserting `waived: [...]`) |
| OC-4 | Oracles run in CI over fixtures + pinned OSS repos | Rung 8 (oracle CI lane; runner-version matrix pinned) |
| OC-5 | Adapters propagate `SoundnessReport.mode` across the FFI | Rung 8 (JS contract test per adapter package — the one seam Rust types can't reach) — closes G7 |
| OC-6 | The fixture set covers every runner pattern-class | Rung 8 (xtask: fixture manifest vs. pattern-class list — the vitest `.tsx` bug class is caught by construction of the fixture matrix, not by luck) |

## Open questions for brainstorming

1. Presence-gated defaults: is "config anchor absent ⇒ provision unneeded" a
   sound inference for each provision, and where is that argument recorded?
2. Oracle cadence: per-PR on fixtures + nightly on OSS repos? What's the
   failure policy when a runner version bump changes list semantics?
3. Waiver granularity: per-provision, per-package, per-path? Does a waiver
   expire (re-prompt after N days) or persist silently forever?
4. Do oracles live in the adapter packages (npm, runs in JS) or in
   `crates/integration-tests` (spawning the runner)? Who owns fixtures?
5. Should `soll diagnose` recommend *removing* waivers when it detects the
   underlying constructs are gone?

## Related briefs

- Polarity for reducers (code-level twin of config polarity):
  [soundness-polarity-reducers.md](soundness-polarity-reducers.md)
- Report/waiver stamping: [soundness-sealed-finalization.md](soundness-sealed-finalization.md)
- Selection-level validation: [soundness-shadow-validation.md](soundness-shadow-validation.md)
