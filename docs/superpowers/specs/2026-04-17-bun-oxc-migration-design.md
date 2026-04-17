# Bun + OXC Migration — Design Spec

## Overview

Replace the JS toolchain across the entire soll monorepo. pnpm → bun (package manager, test runner, bundler). @swc/core → oxc-transform (type stripping in build scripts). Jest/Vitest → bun test. esbuild → bun build. tsc stays for declarations and type checking.

The landing site (`sites/landing`) switches package management and testing to bun but keeps its Next.js build pipeline untouched.

## Scope

### In scope

| Package | Package Mgr | Build | Test | Type Check |
|---------|-------------|-------|------|------------|
| root workspace | pnpm → bun | — | — | — |
| `packages/jest` | bun | ts.transpileModule → oxc-transform | Jest → bun test | tsc (unchanged) |
| `packages/tsc-oracle` | bun | ts.transpileModule → oxc-transform | Jest → bun test | tsc (unchanged) |
| `packages/bun` | bun | ts.transpileModule → oxc-transform | — (no tests) | tsc (unchanged) |
| `packages/build-tools` | bun | — (plain JS) | — | — |
| `crates/napi` | bun | unchanged (Rust + tsc) | — | tsc (unchanged) |
| `.github/actions` | bun | esbuild → bun build | Jest → bun test | tsc (unchanged) |
| `sites/landing` | npm → bun | unchanged (Next.js) | Vitest → bun test | tsc (unchanged) |

### Out of scope

- Next.js internal build pipeline (Turbopack/SWC)
- All Rust tooling (cargo, nextest, clippy)
- tsconfig files (no changes)
- Fumadocs, Shiki, Radix UI, Tailwind (unchanged dependencies)

## Package Manager

### Workspace config

Delete `pnpm-workspace.yaml` and `pnpm-lock.yaml`. Add `workspaces` to root `package.json`:

```json
{
  "workspaces": ["packages/*", "sites/*", "crates/napi", ".github/actions"]
}
```

Run `bun install` to generate `bun.lock`.

### Root package.json cleanup

- Remove `ts-node` from devDependencies (bun runs TS natively)
- Remove `pnpm.onlyBuiltDependencies` config block
- Root scripts change from `pnpm -r build` to `bun run --filter '*' build` (or equivalent)

### Landing site

Delete `sites/landing/package-lock.json`. The landing site joins the bun workspace — its dependencies are resolved through the root `bun.lock`.

## Build Scripts

### packages/jest, packages/tsc-oracle, packages/bun

Each `build.mjs` currently does:
1. Rewrite `-/` import paths (via `build-tools`)
2. Strip types (via `ts.transpileModule`)
3. Emit `.d.ts` (via `tsc --emitDeclarationOnly`)

Step 1 stays identical — `build-tools` is pure string manipulation.

Step 2 changes: replace `ts.transpileModule` with `oxc-transform`:

```js
import { transform } from "oxc-transform";

const rewritten = rewriteImportPaths(source, ...);
const result = transform(filename, rewritten, { sourcemap: true });
writeFileSync(outPath, result.code);
if (result.map) {
  writeFileSync(mapPath, result.map);
}
```

Step 3 stays: `tsc -p tsconfig.build.json` for declaration emission.

Remove `typescript` as an import in `build.mjs` (it's no longer used for transpilation). It remains as a devDependency for `tsc` CLI usage.

Add `oxc-transform` as a devDependency in each package.

### .github/actions

Replace esbuild with bun build in `build.mjs`:

```js
for (const name of actionNames) {
  await Bun.build({
    entrypoints: [join(actionsDir, name, "src", "index.ts")],
    target: "node",
    outdir: join(actionsDir, name, "dist"),
    sourcemap: "linked",
    minify: false,
  });
}
```

Remove `esbuild` from devDependencies.

### crates/napi

Unchanged. The build is `cargo build` + file copy + `tsc`. The only change is `npx tsc` → `bunx tsc` in CI.

### packages/build-tools

Unchanged. Pure JS module with no build step. Runs fine under bun.

## Test Runner

### Migration pattern

All test files update imports to use bun's test module explicitly:

```ts
// Before (Jest globals or @jest/globals)
import { describe, expect, it } from "@jest/globals";
// or bare globals via @types/jest

// After
import { describe, expect, test, mock } from "bun:test";
```

Jest compatibility notes:
- `jest.fn()` → `mock()` from `bun:test` (or `jest.fn()` via bun's Jest compat — but prefer explicit `bun:test` imports)
- `jest.mock()` → `mock.module()` from `bun:test`
- `expect(...).toMatchSnapshot()` → supported by bun test
- `beforeEach`, `afterEach`, `beforeAll`, `afterAll` → same API, import from `bun:test`

### packages/jest, packages/tsc-oracle

- Delete inline Jest config from `package.json`
- Remove `jest`, `@swc/jest`, `@swc/core`, `@types/jest` from devDependencies
- Script: `"test": "bun test"`
- Update test file imports to `bun:test`

### .github/actions

- Delete `jest.config.ts`
- Remove `jest`, `@swc/jest`, `@swc/core`, `@types/jest` from devDependencies
- Script: `"test": "bun test"`
- Update test file imports to `bun:test`

### sites/landing

- Delete `vitest.config.ts`
- Remove `vitest`, `@vitejs/plugin-react`, `vite`, `jsdom`, `@testing-library/jest-dom` from devDependencies
- Keep `@testing-library/react` (works with bun + happy-dom)
- Add `@happy-dom/global-registrator` for DOM environment
- Create `bunfig.toml`:
  ```toml
  [test]
  preload = ["happy-dom"]
  ```
- Script: `"test": "bun test"`
- Update test file imports to `bun:test`
- Update or replace test setup file (`src/test-setup.ts`) for happy-dom

## CI Pipeline

### check-packages job

```yaml
- uses: ./.github/actions/mise
  with:
    install_args: "node bun"

- run: bun install --frozen-lockfile
- name: Compile napi TypeScript loader
  run: cd crates/napi && bunx tsc
- run: bun run --filter './packages/*' build
- run: bun run --filter './packages/*' typecheck
- run: bun run --filter './packages/*' test
```

### publish-npm job

```yaml
- uses: ./.github/actions/mise
  with:
    install_args: "node bun"

- run: bun install --frozen-lockfile
- name: Build napi TypeScript loader
  run: cd crates/napi && bunx tsc
# ... soll-native publish steps unchanged (uses npm publish directly)
- run: |
    VERSION="${{ steps.config.outputs.version }}"
    npm --prefix crates/napi pkg set "version=$VERSION"
    for dir in packages/*/; do
      (cd "$dir" && npm pkg set "version=$VERSION" && bun run build && npm publish --access public --tag latest --no-git-checks)
    done
```

Publishing uses `npm publish` directly per package (bun doesn't have a workspace-aware publish command). The version-setting and build steps run inline.

### Site deploy jobs

Switch from pnpm to bun:

```yaml
- uses: ./.github/actions/mise
  with:
    install_args: "node bun"

- run: bun install --frozen-lockfile
- run: bunx vercel pull ...
- run: bunx vercel deploy ...
```

### scope job

Unchanged (Rust only, no JS).

### build-cli, build-napi, publish-homebrew

Unchanged (Rust only).

## Dependency Changes Summary

### Removed globally

| Package | Reason |
|---------|--------|
| `pnpm-lock.yaml` | Replaced by `bun.lock` |
| `pnpm-workspace.yaml` | Replaced by `workspaces` in package.json |
| `ts-node` | bun runs TS natively |
| `@swc/core` | Replaced by oxc-transform |
| `@swc/jest` | bun test runs TS natively |
| `jest` | Replaced by bun test |
| `@types/jest` | Using bun:test types |
| `jest-watcher` | No longer needed (was peer of packages/jest) |
| `vitest` | Replaced by bun test |
| `vite` | Was only needed for vitest |
| `@vitejs/plugin-react` | Was only needed for vitest |
| `jsdom` | Replaced by happy-dom via bun |
| `@testing-library/jest-dom` | Matchers replaced by bun:test expect |
| `esbuild` | Replaced by bun build |

### Added

| Package | Where | Reason |
|---------|-------|--------|
| `oxc-transform` | packages/jest, tsc-oracle, bun | Type stripping in build scripts |
| `@happy-dom/global-registrator` | sites/landing | DOM environment for bun test |

### Kept

| Package | Reason |
|---------|--------|
| `typescript` | tsc for declarations + type checking |
| `@testing-library/react` | Component testing (works with bun + happy-dom) |
| All Next.js/React/Fumadocs deps | Landing site build unchanged |
