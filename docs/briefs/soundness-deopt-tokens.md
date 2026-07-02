# Brief — Drop-Bomb Deopt Tokens & the Soundness Ledger

> Brainstorming input. Part of the soundness-by-construction family; see
> [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md) for the
> cross-measure review.

## Why this exists

The convention "emit a diagnostic when you bail" already exists and already
rots: `ReactLazyCollector::collect` and `DynamicRequireCollector::collect` take
`_diagnostics: &mut DiagnosticBag` and never touch it. A convention that lives
only in reviewers' heads loses to every deadline. We need *forget-proof*
deopts: constructing one and failing to hand it over must be a test failure,
not a code-review hope.

Direct precedent: rustc's `DiagnosticBuilder` panics on drop if you neither
emit nor cancel it ("drop bomb"). The pattern is proven in the largest Rust
codebase there is.

## Suggested mechanism

```rust
#[must_use]
pub struct Deopt {
    reason: DeoptReason,      // structured cause taxonomy
    span: Option<Span>,
    file: Option<FileId>,
    discharged: bool,
}

impl Drop for Deopt {
    fn drop(&mut self) {
        if !self.discharged && !std::thread::panicking() {
            debug_assert!(false, "undischarged deopt: {:?}", self.reason);
            // Release builds: auto-record into the fallback ledger and log.
            // Fail-open to OVER-selection — never silent.
        }
    }
}
```

- `SoundnessLedger::record(Deopt)` is the **only** discharge path — it consumes
  the token and sets the flag. Private fields prevent bypass.
- The ledger is handed through `ReducerContext` / `CollectorContext`, so every
  analysis site has a discharge point in reach.
- `DeoptReason` is a closed enum (non-literal-dynamic-import, macro-generated,
  unparseable-config, unresolved-specifier, seed-unaccounted, …) so misses from
  shadow validation can be tagged against it 1:1.
- The ledger is consumed by `finalize()` (see
  [soundness-sealed-finalization.md](soundness-sealed-finalization.md)) and
  becomes the `SoundnessReport`.

## Trade-offs

- **Panic-in-drop hazards.** A drop bomb firing during unwinding aborts the
  process; the `std::thread::panicking()` guard is mandatory, and the pattern
  needs a documented invariant comment wherever tokens cross `?` boundaries.
- **Rayon interplay.** Facts extraction is batch-parallel; the ledger must be
  concurrent (sharded per worker + merged, or `Mutex`-wrapped with low
  contention). Panicking drops inside worker threads surface as pool errors —
  test harnesses must not swallow them.
- **Ergonomics/churn.** Deep call stacks that today return `None` must now
  construct and thread tokens; every test touching analysis code needs a ledger
  (or a test-harness default). Non-trivial migration noise.
- **Release-mode fallback needs a home.** Auto-record on drop requires a
  reachable ledger from `Drop` — either a thread-local fallback ledger or
  tokens that carry a ledger handle. Global mutable state vs. fatter tokens.
- **Debug/test-only teeth.** Release builds record-and-continue by design; the
  crash guarantee only holds where tests run. Acceptable: the failure direction
  in release is over-selection plus a report entry, never silence.

## Gaps (what this does not catch)

- **Sites that never construct a token.** The drop bomb fires only if someone
  recognized the bail. Code that doesn't know it's bailing (lexer desync, a
  match arm that falls through) is invisible here — that class belongs to
  conservation identities and the residue detector
  ([soundness-sealed-finalization.md](soundness-sealed-finalization.md)).
- **Junk reasons.** A token can be discharged with a lazy or wrong
  `DeoptReason`. Reason quality is unenforceable by types; the feedback loop is
  shadow-validation miss-tagging against the reason taxonomy.
- **FFI boundary.** Tokens don't cross napi/jni; JS/Kotlin adapters get the
  report, not the mechanism.

## Enforcement

Rule IDs feed the traceability matrix; rungs are defined in the enforcement
ladder in [soundness-aggregate-guarantees.md](soundness-aggregate-guarantees.md).

| ID | Rule | Enforcement |
|----|------|-------------|
| DT-1 | `Deopt` fields private; `SoundnessLedger::record` is the sole discharge | Rungs 1–2 (`soll-soundness` crate seam + visibility); rung 3 trybuild: `discharge_deopt_outside_ledger.rs` expects E0616 |
| DT-2 | Tokens cannot be silently ignored at call sites | Rung 2 (`#[must_use]` + workspace `unused_must_use` deny) |
| DT-3 | The drop bomb fires on undischarged drop (debug/test) | Rung 7 (unit test via `catch_unwind`) |
| DT-4 | Release-mode drop auto-records to the fallback ledger | Rung 7 in a `--release` CI test lane — untestable in debug lanes; lane costed in the aggregate brief |
| DT-5 | `SoundnessReport` constructible only by `finalize` | Rungs 1–2 (private constructor); rung 4 public-API snapshot |
| DT-6 | `DeoptReason` variants map 1:1 to shadow-validation miss tags | Rung 8 (xtask mapping-table check — adding a variant without a tag fails CI) |
| DT-7 | Warm path replays persisted deopts (cold ≡ warm ledger) | Rung 7 (equivalence property test) — closes G4 |

## Open questions for brainstorming

1. Ledger concurrency design: sharded-and-merge vs. lock — and how does the
   warm/cached path (facts loaded from LMDB, no extraction run) replay the
   deopts persisted with cached facts?
2. Do deopts get persisted in `CachedFileFact` (they must, or warm runs lose
   them) — and does that make them part of the store schema version?
3. Token-carries-ledger-handle vs. thread-local fallback for release-mode drop
   recording?
4. The `DeoptReason` taxonomy: what's the initial closed set, and what's the
   process for extending it (must stay 1:1 mappable to shadow-validation miss
   tags)?
5. Should `DiagnosticBag` be absorbed into the ledger (one sink) or stay
   separate (user-facing diagnostics vs. soundness accounting)?

## Related briefs

- Verdicts carry these tokens: [soundness-verdict-types.md](soundness-verdict-types.md)
- The ledger is consumed at finalization: [soundness-sealed-finalization.md](soundness-sealed-finalization.md)
- Recorded deopts gain semantic teeth: [soundness-top-node.md](soundness-top-node.md)
