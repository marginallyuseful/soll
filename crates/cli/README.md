# soll-cli

The `soll` binary — Soll's command-line interface.

**User guide:** see the [getting started guide](../../docs/guides/getting-started.md) for install and usage.

## Why this crate exists

Provides the user-facing entry point for Soll's affected-set computation. The `soll affected` sub-command accepts changed source files and outputs the affected set as JSON. Dependency-manifest changes (lockfiles, `package.json`) among the changed files are auto-detected — see [Lockfile / manifest handling](#lockfile--manifest-handling) below.

## Architecture position

```
cli crate (soll binary)
    │
    ├── soll-graph   — AffectedSet::compute_with_deps
    ├── soll-lockfile — parse → hash → diff pipeline
    └── soll-core    — Vfs, FileId
```

## How to use

```bash
# Source-file-only affected set:
soll affected --changed src/a.ts src/b.ts

# Lockfile / manifest changes are auto-detected -- no flag needed:
soll affected --changed src/a.ts pnpm-lock.yaml
soll affected --base main

# Bazel labels of the packages with an affected file:
bazel test $(soll affected --base main --format bazel-labels)
```

`--format` is `json` (default) or `bazel-labels`. See the
[getting started guide](../../docs/guides/getting-started.md#run-the-affected-tests-with-bazel)
for the rules of the label output.

## Trace audit

`soll audit` runs one test file under a Node preload that records module loads,
file reads and directory listings. It compares the traced reads with the static
closure that test selection uses for the test.

```bash
soll audit --test test/a.test.mjs -- node --test test/a.test.mjs
soll audit --test test/a.test.mjs --json -- npx vitest run test/a.test.mjs
```

The report lists each static miss (a traced read outside the closure) with its
class, and each over-selection (a closure file that the run did not read). A
miss has one class:

- `module`: a source module outside the closure.
- `config`: a test-runner config, a `package.json` or a lockfile.
- `discovery`: a directory listing.
- `data`: any other file, for example a fixture.

When the command exits with a non-zero code or a signal ends it, the report
sets `incomplete` to `true` (the text report prints an `incomplete:` line). The
run can stop before it reads all files, so the lists of misses and
over-selections can be incomplete.

`soll audit` refuses a node on which the tracer cannot trace the test. The
tracer checks the version of each node process that starts, also a node at an
absolute path. The error text states the accepted versions. A run without a
module load exits non-zero. A run without a module or read record of the test
file exits non-zero too. Node 20 has no `module.registerHooks`, so the
tracer cannot record a module load there. On 24.11.0, a `module.register`
loader fails with `ERR_INVALID_RETURN_PROPERTY_VALUE` when an ESM file imports
a CommonJS file. Two probe tests in `crates/cli/tests/tracer_probe_tests.rs`
run the registerHooks cases, see
[trace coverage](../../docs/trace-coverage.md#node-versions).

The command exits 0 when the audit ran, also with misses. It exits non-zero when
node or the command cannot start. The trace format is documented on
`soll_cli::trace_audit::TraceRecord`.

### Batched audit

`--test` takes more than one value. One run of the command then gives one
report for each test file, in the order of the options. With one `--test`, the
output does not change. With more than one and `--json`, `data` is
`{"reports": [...]}`.

```bash
soll audit --test test/a.test.mjs --test test/b.test.mjs --json -- npx vitest run test/a.test.mjs test/b.test.mjs
```

The tracer writes a `test` record when a process or worker thread starts to run
a listed test file. The records of that thread after it belong to the file. A
batched run exits non-zero when a listed test file has no start record. A
runner that keeps one module cache for several test files in one thread, for
example vitest with `isolate: false`, loads a shared module once. Only the
first test file of the thread has it in its read set.

### Trace store and test selection

`soll audit --record` stores the traced inputs of each test file in
`<git-common-dir>/soll/traces` with a content hash, when the command exits 0.
A run that fails, is refused, or has no record of a test file removes the stored
trace of that file. A test file that shares a thread with another test file of
the batch has no stored trace.

`soll affected --trace` adds `data.tests`: the union of the static answer and
the trace rule. `--trace-only` adds the trace rule alone. A test file has the
reason `static`, `trace-changed` (a traced input has another hash now) or
`untraced` (no stored trace, so the test runs). A directory listing selects no
existing test file.

## Lockfile / manifest handling

When a changed path classifies as a dependency manifest (`pnpm-lock.yaml`,
`package-lock.json`, `yarn.lock`, `bun.lock`, `package.json`, `Cargo.lock`),
`soll affected` handles it automatically — there are no `--lockfile-*` flags:

- **Supported JS lockfiles** are diffed precisely against their base
  pre-image (`--base`, defaulting to `HEAD`): the changed packages feed into
  `AffectedSet::compute_with_deps`, so files importing a bumped dependency
  are correctly included.
- **Everything else** (a bare `package.json` dependency edit, an
  unparseable/unsupported lockfile, or no base pre-image available) is
  conservatively **deopted**: the manifest's package (or the whole
  workspace, for a root manifest) is unioned into the affected set and a
  deopt record is surfaced in the JSON envelope's `data.deopts`. A
  manifest-only change is never silently pruned to an empty affected set.

The sole enable/disable mechanism is `soll.toml`:

```toml
[affected]
manifest-deopt = false  # default: true
```

This is not CLI-only: the same logic (`soll_lockfile::manifest` +
`AffectedSet::apply_deopts`) is shared with the napi and JNI bindings, so
`@soll/jest`, `@soll/vitest`, `@soll/bun`, `@soll/playwright`, and the
Kotlin/Gradle integration all get identical F-1 handling.

## How to develop

```bash
# Build:
cargo build -p soll-cli

# Run CLI tests:
cargo xtask verify --filter lockfile_cli

# Run all tests:
cargo xtask verify
```
