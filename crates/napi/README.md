# @file-scopr/native

Node.js bindings for the file-scopr graph engine, built with [napi-rs](https://napi.rs/).

## Why this crate exists

This is the bridge between the Rust core (import graph construction, affected-set computation) and the npm adapter packages (`@file-scopr/jest`, etc.). It compiles to a platform-specific `.node` binary that Node.js can `require()` directly.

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
  package.json       # published as @file-scopr/native in the pnpm workspace
```

The crate is both a Rust library (`lib` crate type for unit testing) and a C dynamic library (`cdylib` for napi-rs). The `#[napi]` attribute is conditionally compiled out during `cargo test` so tests run without a Node.js runtime.

## API

| Function | Description |
|----------|-------------|
| `buildGraph(options)` | Parses files, builds import graph, stores in module state |
| `getAffectedFiles(changedFiles)` | All transitively affected files (source + test) |
| `getAffectedTests(changedFiles)` | Only affected test files |
| `getAffectedTestCases(changedFiles)` | Affected test cases at symbol granularity |

Call `buildGraph()` once, then call any `getAffected*()` function. The graph is held in module-level state until the next `buildGraph()` call.

## Building

```bash
# From workspace root:
pnpm --filter @file-scopr/native build           # debug build
pnpm --filter @file-scopr/native build:release    # release build

# Or directly:
cd crates/napi && node build.mjs [--release]
```

The build script compiles the Rust crate and copies the resulting binary into `crates/napi/` with a platform-specific name (e.g. `filescope-napi.darwin-arm64.node`). The `index.js` loader picks it up automatically.

## Consuming from TypeScript

```ts
import { buildGraph, getAffectedTests } from "@file-scopr/native";

const graph = buildGraph({ root: "/path/to/repo", include: files });
const affected = getAffectedTests(changedFiles);
```

All types are exported from `index.d.ts`: `GraphOptions`, `GraphResult`, `AffectedFile`, `AffectedResult`, `AffectedTestCase`, `Diagnostic`.

## Developing

```bash
# Run Rust unit tests (no Node.js required):
cargo test -p filescope-napi

# Build and run smoke test via jest package:
pnpm --filter @file-scopr/native build
pnpm --filter @file-scopr/jest test
```
