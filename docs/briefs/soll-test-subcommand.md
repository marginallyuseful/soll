# Brief: `cargo nextest-soll` — Rust/nextest adapter

## Context

Rust test filtering in CI uses a brittle 75-line shell script that re-derives test metadata soll already computes. The JS adapters (`@soll/jest`, `@soll/bun`) work because they **own the test invocation** — soll computes the affected set and calls the runner programmatically. Rust should work the same way.

Nextest has no plugin system. But the JS adapters don't use plugins either: Jest has TestSequencer (a class override), Bun has a loader hook. Both are thin wrappers that call soll's library API and feed the result to the runner.

The soll CLI is language/tool-agnostic — it doesn't contain stack-specific code. So the nextest integration belongs in a **separate binary**, following the same pattern as the JS adapters: a dedicated crate that depends on soll's library and wraps nextest.

**Target DX:**
```bash
# Local — tests affected by uncommitted changes
cargo nextest-soll

# CI — tests affected since base ref
cargo nextest-soll --base HEAD~1

# Pass-through nextest args
cargo nextest-soll --base HEAD~1 -- --no-fail-fast --retries 2
```

## Soll adapter model

All soll adapters — regardless of language or runner — follow a 4-step pattern:

### Step 1: Discover changes
What files changed since the baseline?

| Adapter | Mechanism |
|---------|-----------|
| `@soll/jest` | `getChangedFiles(gitRoot)` via NAPI (merge-base diff) |
| `@soll/bun` | `git diff --name-only HEAD` via execSync |
| `cargo nextest-soll` | `--base <ref>` for CI, git dirty files for local |

### Step 2: Build graph + compute affected set
What's transitively impacted by those changes?

All adapters call the same soll core API — the only difference is the binding layer:
- **JS adapters**: `new Soll({ root, include })` → `scope.getAffectedFiles(changedFiles)` (NAPI)
- **Rust adapters**: `CachedGraphBuilder::new(root, config).build(vfs)` → `AffectedSet::compute()` (library crate)

### Step 3: Map affected set to runner-specific selection
How does the runner identify which tests to run/skip?

This is where adapters diverge. Each runner has its own selection mechanism:
- **Jest**: File paths — intersect affected paths with Jest's test file list
- **Bun**: Module replacement — replace non-affected test modules with `export {}` at load time
- **nextest**: Filter expressions — read `rust.nextest_filter` annotations, join into `-E` expression

### Step 4: Feed selection to the runner
Execute the filtered run.

There are two integration styles:

**Direct integration** — The runner has a hook/plugin system. The adapter plugs in. The runner owns execution; the adapter only provides the selection.
- `@soll/jest`: TestSequencer plugin — Jest calls `sort(tests)`, adapter returns filtered list
- `@soll/bun`: Bun.plugin loader hook — Bun loads files through the plugin, adapter replaces non-affected tests

**CLI wrapper** — The runner has no hook system. The adapter wraps the runner invocation. The adapter owns execution and passes the selection as CLI args.
- `cargo nextest-soll`: Builds filter expression, execs `cargo nextest run -E "<filter>"`

Both styles follow the same 4-step pattern. The difference is where step 4 happens — inside the runner process (direct) or outside it (wrapper).

### Adapter contract

Every soll adapter, regardless of style, must:
1. **Fail open** — if soll fails (git unavailable, parse error, etc.), run all tests. Never break the test suite.
2. **Be zero-config** — the adapter auto-discovers files via git and auto-enables the enrichment pipeline it needs. No `soll.toml` required.
3. **Be a thin layer** — the adapter contains only runner-specific glue. All graph building, change detection, and affected-set computation comes from soll's shared libraries.

## Bugs to fix first

### Bug 1: Annotations invisible in CLI output
`RustTestFilterEnricher` uses `set()` (postcard binary) but CLI's `annotations_for_file()` only deserializes JSON → silently dropped.

**Fix:** `set()` → `set_json()` at lines ~92 and ~101 of `rust_test_filter.rs`.

### Bug 2: Integration tests (`tests/*.rs`) not handled
`derive_module_path()` requires `/src/` segment. `tests/` files return `None` → skipped.

**Fix:** In the enricher, after `derive_module_path` returns `None`, check for `tests/<stem>.rs` pattern and produce `package(<pkg>) & binary(<stem>)` filter. Nextest compiles each `tests/*.rs` as a binary named after the stem.

**Files:**
- `crates/graph/src/reducer/builtins/rust_test_filter.rs`

## New: `cargo nextest-soll` binary

### Architecture

New crate: `crates/nextest-soll/`
- Binary name: `cargo-nextest-soll` (cargo subcommand convention)
- Depends on: `soll-graph`, `soll-discovery`, `soll-core`, `soll-facts`, `soll-resolver`, `soll-store` (library crates)
- Does NOT depend on `soll-cli` — it's a peer, not a child

This mirrors how `@soll/jest` depends on `@marginallyuseful/soll-native` (the NAPI binding) but not on the soll CLI.

### How it works

Following the adapter model:

1. **Discover changes**: `--base <ref>` → `soll affected --base`, or no flag → git dirty files
2. **Build graph + affected set**: Call soll library API directly (no subprocess, no JSON round-trip)
3. **Map to nextest selection**: Read `rust.nextest_filter` annotations from graph nodes, join with ` | `, dedup whole-package filters
4. **Feed to runner**: Exec `cargo nextest run -E "<filter>" [-- user-args]`

Fallback chain: file-level filter → crate-level `-p` flags → full suite.

### CLI args

```
cargo nextest-soll [OPTIONS] [-- <nextest-args>...]

Options:
  --base <REF>       Git ref to diff against (CI mode). Without this, uses uncommitted changes.
  --changed <FILES>  Explicit changed file list (overrides git detection)
  --exclude <PKG>    Exclude package from test run (repeatable)
```

Everything after `--` passes through to `cargo nextest run`.

### Auto-enable enricher
The adapter forces `rust_test_filters = true` in the pipeline config. Users don't need to configure anything in `soll.toml`.

## CI cleanup

Replace the check-crates test step with:

```yaml
- name: Build soll
  run: cargo build --release --bin soll --bin cargo-nextest-soll

- run: cargo fmt --check
- run: cargo clippy -- -D warnings

- name: Run affected tests
  run: |
    cargo nextest-soll \
      --base "${{ steps.checkout.outputs.base-ref }}" \
      --exclude soll-napi \
      --exclude soll-jni
```

**File:** `.github/workflows/ci.yml`

## Files to modify

| File | Change |
|------|--------|
| `crates/graph/src/reducer/builtins/rust_test_filter.rs` | Fix `set` → `set_json`, add `tests/*.rs` → `binary(stem)` |
| `crates/nextest-soll/` | **New crate** — `cargo-nextest-soll` binary |
| `.github/workflows/ci.yml` | Replace shell script with `cargo nextest-soll` |

## Verification

1. `cargo xtask verify` passes (fmt + clippy + nextest)
2. `cargo nextest-soll --base HEAD~1` runs scoped tests locally
3. `cargo nextest-soll` with dirty files runs only affected tests
4. CI `check-crates` job uses `cargo nextest-soll` and passes
5. Test count is reduced vs full suite (file-level, not just crate-level)
