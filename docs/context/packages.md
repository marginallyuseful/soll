# npm Packages

## Overview

All npm packages live under `packages/`. They are the public integration surface — tool-specific adapters consuming the Rust core via napi-rs bindings.

## Workspace root

```json
{
  "workspaces": ["packages/*", "sites/*", "crates/napi", ".github/actions"],
  "scripts": {
    "build": "bun run --filter '*' build",
    "test": "bun run --filter '*' test",
    "typecheck": "bun run --filter '*' typecheck",
    "format": "oxfmt packages/ sites/ crates/napi/ .github/actions/ ...",
    "format:check": "oxfmt --check ..."
  }
}
```

Package manager: **bun** (with `bun.lock`). Formatters: **oxfmt** for TS/JS/MDX.

## Packages

### @marginallyuseful/soll-jest (`packages/jest/`)

Jest plugin for scoping test runs to affected files. Reads jest.config.js, calls `buildGraph` via napi, filters tests to affected set.

- **Exports:** Jest preset, filter function, programmatic API
- **Key API:** `preset` (jest config preset), `filterAffectedTests(graph, changedFiles?, testFiles?)`
- **Depends on:** `@soll/native`
- **Built from:** TypeScript → ESM + CommonJS

### @marginallyuseful/soll-vitest (`packages/vitest/`)

Vitest plugin for scoping test runs to affected files.

- **Exports:** Vitest plugin, sequencer, filter API
- **Key API:** `defineConfig` (vitest plugin wrapper), `sequencer` (test sequencer)
- **Depends on:** `@soll/native`
- **Built from:** TypeScript → ESM + CommonJS

### @marginallyuseful/soll-bun (`packages/bun/`)

Bun test integration via preload hook.

- **Exports:** Preload hook, filter function
- **Depends on:** `@soll/native`
- **Built from:** TypeScript → ESM + CommonJS

### @marginallyuseful/soll-build-tools (`packages/build-tools/`)

Shared build utilities for workspace packages. esbuild config wrapper that rewrites `-/` import paths.

- **Exports:** Build helper, esbuild config builder
- **Depends on:** `esbuild`

### @marginallyuseful/tsc-oracle (`packages/tsc-oracle/`)

Ground-truth import graph via TypeScript compiler API. Used for oracle testing — validates soll's resolver against tsc's actual resolution.

- **Exports:** Programmatic API, CLI tool (`tsc-oracle`)
- **Depends on:** `typescript`
- **Built from:** TypeScript → ESM

## napi binding (`crates/napi/`)

Published as `@soll/native` with platform-specific binaries (optionalDependencies pattern). Platform matrix: macOS arm64/x64, Linux x64/arm64 (GNU).

The napi crate has both a Rust side (`lib.rs`, `graph_api.rs`, `conversions.rs`) and a JS side (`index.js` — platform-aware binary loader).

## Adapter pattern

All adapters follow the same pattern:
1. Read tool config (test patterns, entry points)
2. Call `buildGraph(rootDir)` via napi binding
3. Call `getAffectedTests(graph)` or `getAffectedFiles(graph)`
4. Translate affected set to tool-specific invocation
