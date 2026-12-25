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

A filtered run passes one `-p` for each package with a selected test when the root `Cargo.toml` has a `[workspace]` table. Then a member that is not the root package, or that is outside `default-members`, runs its selected tests, and cargo does not build the other members. The run passes `--workspace` instead when one of these is true:

- the filter names a package that is no member;
- you give `--exclude`, before or after `--`;
- an argument after `--` needs every package: `--features` or `-F`, `--lib`, `--bin`, `--bins`, `--test`, `--tests`, `--example`, `--examples`, `--bench`, `--benches`, `-E`, `--filterset` or `--filter-expr`.

The full-suite fallback passes `--workspace` unless your arguments choose packages or name a reused build.

With `--archive-file` or `--binaries-metadata` after `--`, the adapter adds no package argument, because nextest reads the packages from the reused build. It then drops `--exclude` too: the filter still leaves out those packages, and the fallback runs them.

The adapter reads only the `Cargo.toml` of the current folder. Run it from the folder of the workspace manifest.

The adapter adds no `-p` and no `--workspace` when the arguments after `--` contain one of these. Your choice of packages then decides which tests run, also in the fallback.

- `-p` or `--package`, also joined to `-r` or `-v`
- `--workspace` or `--all`
- `--manifest-path` of a manifest that is not the root manifest

A lone `--exclude NAME` or `--exclude=NAME` after `--` is not a package choice. Cargo accepts `--exclude` only with `--workspace`, so the adapter adds `--workspace` in a filtered run and in the fallback. The adapter adds it only once when you also give `--workspace` or `--all`.

`-p` or `--package` together with `--exclude` after `--` is a package choice. The adapter adds no `--workspace`, and cargo rejects the command.

With `--exclude` before `--` and your own package choice, the adapter adds `--workspace`. Cargo then ignores your choice and runs every package but the excluded ones.

A root `Cargo.toml` without `[workspace]` (a single package, or a member folder of a parent workspace) gets no flag in a filtered run unless you give `--exclude` before `--`. So the run does not build the other members of a parent workspace. The fallback passes `--workspace` unless your arguments choose packages.

## Limits

A selected member that enables a feature of another selected package still unifies that feature. Example: `m` enables `strict` on `rootpkg`, and a test of `rootpkg` has `cfg(not(feature = "strict"))`. A run with `-p m -p rootpkg` does not build that test, and the run passes.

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
