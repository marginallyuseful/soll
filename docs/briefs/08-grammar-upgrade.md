# Feature Brief 08 — Tree-sitter TypeScript Grammar Upgrade

## Problem

The oracle comparison report (2026-03-29) identifies **Issue C**: the tree-sitter `LANGUAGE_TYPESCRIPT` grammar rejects 9 valid TypeScript files in the effect-ts repository, blocking the entire integration suite before oracle comparison can run.

Examples of failing syntax from effect-ts (`packages/cluster/src/Envelope.ts`):

```typescript
// satisfies keyword (TypeScript 4.9+)
export const PartialEncoded = Schema.Union(...) satisfies Schema.Schema<
  Envelope.PartialEncoded,
  Envelope.Encoded
>

// Variance modifiers in generics (TypeScript 4.7+)
export interface Request<in out Rpc extends Rpc.Any> {
  readonly [TypeId]: TypeId
}
```

Root cause: the `tree-sitter-typescript` dependency is vendored at `/tmp/ts-grammar` — a fragile, ephemeral path. The grammar version lags behind TypeScript's syntax evolution, failing on constructs introduced after TypeScript ~4.7 (e.g. `satisfies`, `using`/`await using`, `const` type parameters, accessor keywords in classes, complex generic function type positions).

**Grammar strategy — optimistic patching:** We maintain a fork at `marionebl/tree-sitter-typescript:main` that carries patches for newer TypeScript syntax ahead of upstream `tree-sitter/tree-sitter-typescript`. The workflow is: (1) identify failing syntax, (2) patch the fork, (3) contribute fixes upstream, (4) consume the fork as a git dependency until upstream merges. See `docs/tech-strategy.md` § "Tree-sitter grammar maintenance" for the full approach.

### Impact

- effect-ts: entirely blocked (9 parse errors → suite panics at Step 1 of `assert_standard_suite`)
- Any repo using post-4.7 syntax will hit the same wall as upstream repos evolve

## Desired outcome

```bash
# effect-ts passes the standard suite (zero ParseErrors)
cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'
```

## Resolution (2026-03-29)

Grammar upgraded via git submodule at `vendor/tree-sitter-typescript/` (tracking `marionebl/tree-sitter-typescript:master`). Cargo path dependency in `crates/parser/Cargo.toml`.

**Verification result:** effect-ts integration suite passes (1 test, 0 failures, ~77s). All 9 parse errors from Issue C are resolved.

```
cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'
     Summary [  76.927s] 1 test run: 1 passed (1 slow), 32 skipped
```

## Changes

### 1. Replace `/tmp/ts-grammar` path dependency with submodule

**File:** `crates/parser/Cargo.toml`

```toml
# Before
tree-sitter-typescript = { path = "/tmp/ts-grammar" }

# After — submodule with patched fork
tree-sitter-typescript = { path = "../../vendor/tree-sitter-typescript" }
```

### 2. Verify effect-ts integration suite passes

No code change — confirmed the grammar upgrade resolves all 9 parse errors.

## Key files

| File | Role |
|------|------|
| `crates/parser/Cargo.toml` | Grammar dependency declaration |
| `crates/parser/src/typescript.rs:24-27` | Grammar loading (`LANGUAGE_TYPESCRIPT`) |
| `crates/parser/tests/edge_case_tests.rs` | Parser edge case tests |
| `crates/integration-tests/src/suite.rs:75-91` | Step 1 ParseError assertion |
| `crates/core/src/error.rs` | `ErrorCode::ParseError` definition |

## Verification

```bash
# 1. Existing + new parser tests pass
cargo xtask verify --filter "edge_case"

# 2. Full pipeline (no regressions)
cargo xtask verify

# 3. effect-ts integration suite — zero ParseErrors
cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'
```

## Out of scope

- TSX support (`.tsx` file parsing with `LANGUAGE_TSX`) — separate brief
- Issues A/B (relative import resolution, dist artifact resolution) — separate brief
- Issue D (workspace discovery for non-pnpm repos) — separate brief
