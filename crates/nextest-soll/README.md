# nextest-soll

Rust test adapter that wraps `cargo nextest run` with soll's import-graph-aware change detection. This is the Rust equivalent of `@soll/jest` -- a thin adapter that owns the test invocation and scopes it to only the tests affected by a change.

## Architecture

This crate sits alongside the soll CLI as a peer binary. It follows the soll adapter model:

1. **Discover changes** -- `--base <ref>` for CI, git dirty files for local
2. **Build graph + compute affected set** -- calls soll library API directly (no subprocess, no JSON round-trip)
3. **Map to nextest selection** -- reads `rust.nextest_filter` annotations from affected graph nodes
4. **Feed to runner** -- execs `cargo nextest run -E "<filter>"` with the composed filter expression

The adapter auto-enables the `rust_test_filters` enricher in the pipeline config, so no `soll.toml` configuration is required.

## Usage

```bash
# Local -- tests affected by uncommitted changes
cargo nextest-soll

# CI -- tests affected since base ref
cargo nextest-soll --base HEAD~1

# Explicit changed files
cargo nextest-soll --changed crates/parser/src/rust.rs

# Exclude packages from test run
cargo nextest-soll --exclude soll-napi --exclude soll-jni

# Pass-through nextest args
cargo nextest-soll --base HEAD~1 -- --no-fail-fast --retries 2
```

## CLI arguments

| Argument | Description |
|----------|-------------|
| `--base <REF>` | Git ref to diff against (CI mode). Without this, uses uncommitted changes. |
| `--changed <FILES>` | Explicit changed file list (overrides git detection). |
| `--exclude <PKG>` | Exclude package from test run (repeatable). |
| `-- <ARGS>` | Arguments passed through to `cargo nextest run`. |

## Package selection

A filtered run passes `--workspace` to `cargo nextest run` when the root `Cargo.toml` has a `[workspace]` table. Then a member that is not the root package, or that is outside `default-members`, runs its selected tests.

The adapter adds no `--workspace` when the arguments after `--` contain `-p`, `--package`, `--workspace`, `--all`, `--exclude`, or a `--manifest-path` that is not the root manifest. A root `Cargo.toml` without `[workspace]` (a single package, or a member folder of a parent workspace) gets no flag, so a run never builds the other members of a parent workspace.

## Fail-open behavior

If any step fails (graph build, change detection, filter extraction), the adapter prints a warning to stderr and falls back to running nextest without filters (full suite). The test run is never broken because soll failed.

## Development

```bash
# Build the binary
cargo build --bin cargo-nextest-soll

# Run the filter composition tests
cargo nextest run -p nextest-soll

# Run with verify
cargo xtask verify --filter filter_composition
```
