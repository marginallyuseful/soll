# @soll/native

Node.js bindings for the soll graph engine, built with [napi-rs](https://napi.rs/).

**Prerequisites:** [Install soll](../../docs/guides/getting-started.md) and run `soll diagnose --write` in your project first.

## Why this crate exists

This is the bridge between the Rust core (import graph construction, affected-set computation) and the npm adapter packages (`@soll/jest`, etc.). It compiles to a platform-specific `.node` binary that Node.js can `require()` directly.

## Architecture

```
crates/napi/
  src/
    lib.rs           # entry point — re-exports modules
    conversions.rs   # Rust ↔ JS type conversions (#[napi(object)] structs)
    graph_api.rs     # napi-exported functions + module-level graph state
  build.rs           # napi-build setup + macOS linker flags
  build.mjs          # Node.js build script (cargo build + copy binary)
  index.js           # platform-aware binary loader
  index.d.ts         # TypeScript type definitions for all exports
  package.json       # published as @marginallyuseful/soll-native in the bun workspace
```

The crate is both a Rust library (`lib` crate type for unit testing) and a C dynamic library (`cdylib` for napi-rs). The `#[napi]` attribute is conditionally compiled out during `cargo test` so tests run without a Node.js runtime.

## API

| Function                             | Description                                                     |
| ------------------------------------ | --------------------------------------------------------------- |
| `new Soll(options)`                  | Parses files, builds the import graph, holds it in the instance |
| `getAffectedFiles(changedFiles)`     | All transitively affected files (source + test)                 |
| `getAffectedTestFiles(changedFiles)` | Affected files selected for running tests                       |

Construct `new Soll(options)` once, then call `getAffectedFiles()` or `getAffectedTestFiles()`. Each instance holds its own graph.

`getAffectedFiles(changedFiles)` follows every edge. It takes no second argument. A second argument, for example `{ task: "test" }`, throws an Error that names `getAffectedTestFiles`.

Test runners select tests with `getAffectedTestFiles(changedFiles)`. It skips explicit type-only edges and keeps a test that loads a barrel.

The result of `getAffectedFiles` lists each changed Bazel file in `bazelChanges` as `{ path, kind, package }`. The list is the same for every task. It is empty when no Bazel file changed.

## Building

```bash
# From workspace root:
bun run --filter @marginallyuseful/soll-native build           # debug build
bun run --filter @marginallyuseful/soll-native build:release    # release build

# Or directly:
cd crates/napi && node build.mjs [--release]
```

The build script compiles the Rust crate and copies the resulting binary into `crates/napi/` with a platform-specific name (e.g. `soll-napi.darwin-arm64.node`). The `index.js` loader picks it up automatically.

## Consuming from TypeScript

```ts
import { Soll } from "@marginallyuseful/soll-native";

const soll = new Soll({ root: "/path/to/repo", include: files });
const affected = soll.getAffectedTestFiles(changedFiles);
```

The types are exported from `index.d.ts`, for example `GraphOptions`, `GraphResult`, `AffectedFile`, `AffectedResult`, `BazelChange` and `Diagnostic`.

## Developing

```bash
# Run Rust unit tests (no Node.js required):
cargo test -p soll-napi

# Build and run smoke test via jest package:
bun run --filter @marginallyuseful/soll-native build
bun run --filter @marginallyuseful/soll-jest test
```
