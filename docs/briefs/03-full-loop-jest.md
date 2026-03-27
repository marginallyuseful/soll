---
Feature Brief: Full Loop — Parser, Resolver, Graph Engine, Jest Integration
Target repo: github-platform monorepo (internal)

## Problem

file-scopr has comprehensive documentation and tooling infrastructure but zero core implementation. No crate beyond `xtask` and the empty `core` stub exists. To prove the architecture works end-to-end, we need the full data pipeline (parse → resolve → graph) plus a real integration (Jest) exercised against a real monorepo.

## Target repo profile

A pnpm monorepo (~787 TypeScript files, 0 TSX, ~75+ workspace packages) containing GitHub Actions, Lambda-based apps, shared libraries, and CDK infrastructure. Hosted at a private GitHub org (used only for cloning during integration tests — no references to the org name appear in file-scopr code or output).

**Structural characteristics:**

| Property | Value |
|----------|-------|
| Package manager | pnpm with `pnpm-workspace.yaml` |
| Workspace protocol | `workspace:*` exclusively |
| Module system | ESM import/export syntax (tsconfig `module: "CommonJS"` is output-only) |
| Path aliases | None — no tsconfig `paths` |
| Cross-package imports | Scoped workspace package names (e.g. `@scope/logger`) |
| Intra-package imports | Relative paths (`./`, `../`), no extensions |
| Barrel files | `export *` pattern in `libs/*/src/index.ts` |
| Entry points | `"main": "src/index.ts"` (source-level, not compiled) |
| Third-party deps | `@octokit/*`, `zod`, `@actions/core`, `@aws-lambda-powertools/*`, etc. |
| Test framework | Jest with `ts-jest`, test files in `__tests__/` dirs, `*.test.ts` pattern |
| ESLint | v9 flat config (`eslint.config.mjs`), `typescript-eslint`, `prettier` |
| Test match | `**/*.test.ts` (excludes `**/integration/**`) |

**Workspace packages (sample):**

```
libs/
  constants/          # shared constants
  constructs/         # CDK constructs
  env-config/         # environment configuration
  github/             # Octokit provider
  github-events/      # GitHub event types
  logger/             # structured logger
  jwt/                # JWT utilities
  slack/              # Slack client
apps/
  automerge/          # imports: env-config, logger, github, constants
  code-review-bot/    # imports: env-config, logger, github
  release-bot/        # imports: env-config, logger, github, constants
  pr-advisor-bot/     # imports: env-config, logger, github
  actions-checker/    # imports: env-config, logger
  ... (~25 more apps)
actions/
  pnpm-workspace-matrix/
  calculate-version/
  ... (~15 more actions)
configs/
  eslint/             # shared eslint config
  jest/               # shared jest config
  typescript/         # shared tsconfig
  prettier/           # shared prettier config
```

## Scope

Build the core pipeline (parser → resolver → graph engine) and a Jest integration, validated against the target repo. This is a multi-plan effort. The Jest integration operates at two granularity levels:

1. **File granularity:** only execute test files that are in the affected set
2. **Symbol granularity:** within affected test files, only run the specific test cases (`describe`/`it`/`test` blocks) whose imports are affected

**Affected components:** core, parser, resolver, graph, napi, new `packages/jest/` adapter

**Language scope:** TypeScript only. Rust language support is explicitly deferred.

## Desired outcome

```bash
# End state: Jest integration consumes file-scopr graph to scope test runs
cd /path/to/target-repo
file-scopr affected --base main --files src/libs/logger/src/index.ts --format json
# → returns affected files + affected test cases

# Jest integration — file granularity:
# Only execute test files whose imports are in the affected set
npx jest --selectProjects automerge --testPathPattern 'affected-test-file.test.ts'

# Jest integration — symbol granularity:
# Within an affected test file, only run test cases that use affected symbols
npx jest --selectProjects automerge --testNamePattern 'test case that uses affected symbol'
```

## Plan breakdown

This brief should produce **multiple plans** that can be implemented sequentially:

### Plan 1: Foundation (`core` crate)
- Error types with source-located diagnostics (file path, span, code, message, help)
- String interner (file paths, specifiers, symbol names → u32 IDs)
- Common types: `FileId`, `Span`, `SymbolId`, `ModuleSpecifier`
- Workspace discovery types (workspace root, package entries)

### Plan 2: Parser (`parser` crate)
- Tree-sitter integration for TypeScript (not TSX for now — target repo is pure TS)
- Import extraction: named, default, namespace, side-effect, dynamic (literal only)
- Export extraction: named, default, wildcard re-export, named re-export
- Type-only imports/exports (flagged but still tracked for graph edges)
- Non-TS imports (CSS, JSON) → file-level edges
- Malformed file handling → graceful fallback
- Test case extraction: `describe`/`it`/`test` blocks with their string names and the symbols they reference (imports used within each block's scope). This enables symbol-granularity test selection.

### Plan 3: Resolver (`resolver` crate)
- TypeScript-only resolver implementing `bundler` resolution semantics
- Extension probing: `.ts`, `.tsx`, `.d.ts`, `/index.ts`, `/index.tsx`
- `package.json` `main` field resolution
- `package.json` `exports` field resolution (conditional, subpath, wildcard)
- `workspace:*` / `workspace:^` / `workspace:~` protocol resolution
- Workspace topology discovery behind a `WorkspaceDiscovery` trait — pnpm implementation only for now:
  - pnpm: `pnpm-workspace.yaml` parsing
  - The trait must be designed so npm (`package.json` `workspaces` field) and yarn can be added later without changing consumers
- Barrel file / re-export resolution (`export *` chain following)
- **Not needed for target repo** (defer): tsconfig `paths`, `baseUrl`, project references

### Plan 4: Graph engine (`graph` crate)
- DAG construction from parsed imports + resolved paths
- Cycle detection with full path reporting
- Affected-set computation (full transitive closure from changed files)
- Affected tests (filter affected set by test file patterns)
- Content-hash-based cache invalidation (per-file SHA-256 or xxHash)
- Property tests: DAG invariant, monotonicity, idempotency

### Plan 5: napi bindings + Jest integration
- napi-rs bindings exposing: `buildGraph`, `getAffectedFiles`, `getAffectedTests`, `getAffectedTestCases`
- `@file-scopr/jest` — Jest integration that:
  1. Reads Jest config to discover test file patterns (`testMatch` / `testPathPattern`)
  2. Calls `buildGraph` + `getAffectedFiles` via napi to determine affected test files (file granularity)
  3. Calls `getAffectedTestCases` to determine which `describe`/`it`/`test` blocks within affected files use affected symbols (symbol granularity)
  4. Produces Jest-compatible output: `--testPathPattern` for file filtering + `--testNamePattern` for test case filtering
  5. Can operate as a custom Jest runner, a `globalSetup` module, or a standalone CLI wrapper — design TBD during planning
- Integration tests against a checkout of the target repo

## Test cases derived from target repo

These test cases are extracted from the actual structure and import patterns of the target repo and should be used as integration-level fixtures.

### Parser test cases (from real imports found in the repo)

| # | Source pattern | File | Expected extraction |
|---|---------------|------|-------------------|
| P1 | Named workspace import | `apps/automerge/src/env.ts` | `Import { names: ["createEnvConfig", "z", "createServiceSchema", "createGithubAppSchema"], source: "@scope/env-config" }` |
| P2 | Single named import from workspace | `apps/automerge/src/logger.ts` | `Import { names: ["PLogger"], source: "@scope/logger" }` |
| P3 | Relative import with destructuring | `apps/automerge/src/clients/github-pull-request.ts` | Multiple imports: `../logger`, `../types`, `./github-types`, `./queries/pull-request-queries`, `../libs/graphql-error-handler` |
| P4 | Third-party scoped package | Various | `Import { source: "@octokit/graphql" }`, `Import { source: "@octokit/rest" }` |
| P5 | Namespace import | Various | `import * as core from '@actions/core'` → `Import { namespace: "core", source: "@actions/core" }` |
| P6 | Barrel re-export | `libs/github/src/index.ts` | `ReExport { wildcard: true, source: "./octokit-provider" }`, `ReExport { wildcard: true, source: "./github-files" }` |
| P7 | Barrel re-export (env-config) | `libs/env-config/src/index.ts` | `ReExport { wildcard: true, source: "./env-config" }`, `ReExport { wildcard: true, source: "./schemas" }` |
| P8 | Zod schema import | Various | `Import { names: ["z"], source: "zod" }` |

### Resolver test cases (from real resolution paths in the repo)

| # | Scenario | Input | Expected resolution |
|---|----------|-------|-------------------|
| R1 | Workspace package resolves to source | `@scope/logger` from `apps/automerge/` | → `libs/logger/src/index.ts` (via `"main": "src/index.ts"` in `libs/logger/package.json`) |
| R2 | Workspace package resolves to source (env-config) | `@scope/env-config` from `apps/automerge/` | → `libs/env-config/src/index.ts` |
| R3 | Relative import with extension probing | `../logger` from `apps/automerge/src/clients/` | → `apps/automerge/src/logger.ts` |
| R4 | Relative import into subdirectory | `./clients/github-pull-request` from `apps/automerge/src/` | → `apps/automerge/src/clients/github-pull-request.ts` |
| R5 | Index file resolution | `./queries` from a directory | → `./queries/index.ts` if it exists |
| R6 | Workspace topology discovery | Root `pnpm-workspace.yaml` | Discovers all ~75+ packages in `apps/*`, `libs/*`, `actions/*`, `configs/*`, `tools/*`, `ops/cdk`, `.github` |
| R7 | `workspace:*` protocol in package.json | `"@scope/logger": "workspace:*"` | Resolves to `libs/logger/` |
| R8 | Third-party package (no resolution needed) | `@octokit/graphql` | Marked as external, no filesystem resolution |
| R9 | Barrel re-export chain | Import `PLogger` from `@scope/logger` | Follows: `libs/logger/src/index.ts` → `export *` → actual source file |
| R10 | Cross-package transitive | `apps/automerge` → `@scope/env-config` → re-exports from `./schemas` | Full chain resolved |

### Graph engine test cases (from repo dependency structure)

| # | Scenario | Setup | Expected |
|---|----------|-------|----------|
| G1 | Shared lib change propagates | Change `libs/logger/src/index.ts` | Affected set includes all apps importing the logger lib (~15+ apps) |
| G2 | App-local change is contained | Change `apps/automerge/src/lambda/automerge-handler.ts` | Affected set is only files within `apps/automerge/` that depend on it |
| G3 | Config package change is wide | Change `configs/typescript/tsconfig.json` | Not a TS file — excluded from import graph (config changes are out-of-band) |
| G4 | Lib internal change propagates through barrel | Change `libs/env-config/src/schemas.ts` | Affected: `libs/env-config/src/index.ts` (re-exports it) + all consumers of the env-config lib |
| G5 | Disconnected packages | Change `apps/github-backup/src/index.ts` | Does NOT affect `apps/automerge/` (no dependency path) |
| G6 | Diamond dependency | `apps/X` → `libs/logger` + `libs/env-config`, both → `libs/constants` | Change `libs/constants` → affected includes `libs/logger`, `libs/env-config`, `apps/X` |
| G7 | Affected tests | Change `libs/logger/src/logger.ts` | Affected test files: all `*.test.ts` in packages that import the logger lib |
| G8 | Full graph builds without errors | Build graph for entire repo | Zero parse errors, zero resolution errors for workspace-internal imports |
| G9 | Graph size sanity | Build full graph | ~787 file nodes, edges > 0, no isolated TS files within packages |
| G10 | Performance | Full graph build | Completes in <10s for ~787 files |

### Jest integration test cases

#### File granularity

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| J1 | Shared lib change → affected test files | Changed: `libs/logger/src/logger.ts` | Jest runs only test files in packages that import the logger lib, not all ~787 files |
| J2 | App-local change → scoped tests | Changed: `apps/automerge/src/env.ts` | Jest runs only `apps/automerge/**/*.test.ts` files that depend on `env.ts` |
| J3 | No changes = no tests | Changed: [] | Jest runs nothing (or reports "no affected tests") |
| J4 | New file (not in graph) | Changed: `apps/new-app/src/index.ts` | Falls back to running all tests in `apps/new-app/` |
| J5 | Multiple changed files | Changed: `libs/logger/src/logger.ts` + `libs/env-config/src/schemas.ts` | Union of both affected test file sets |

#### Symbol granularity

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| J6 | Test case uses affected symbol | Changed: `libs/logger/src/logger.ts` exports `PLogger`. Test file imports `PLogger` and uses it in `it('logs messages', ...)` | Only `logs messages` test case runs, not other test cases in the same file that don't use `PLogger` |
| J7 | Test case uses unaffected symbol | Same change as J6. Another test case in the same file only uses `@scope/env-config` | That test case is skipped |
| J8 | `describe` block scoping | A `describe` block imports and uses `PLogger` in `beforeEach`. Inner `it` blocks inherit the dependency | All `it` blocks inside that `describe` are affected |
| J9 | Top-level import used in some tests | File imports `{ PLogger, createEnvConfig }`. Change only affects `PLogger`. Test A uses `PLogger`, test B uses `createEnvConfig` | Only test A runs |
| J10 | Wildcard re-export change | Change in `libs/env-config/src/schemas.ts`, re-exported via `export *` in `index.ts`. Test imports `createServiceSchema` from `@scope/env-config` | Test cases using `createServiceSchema` are affected |

## Constraints

- **TypeScript only** — Rust language support is deferred. Remove Rust from parser/resolver scope.
- **ESM import/export syntax** — The target repo uses ESM `import`/`export` statements in source. The `module: "CommonJS"` tsconfig setting only affects output and is irrelevant to static analysis.
- **No tsconfig `paths`** — The target repo doesn't use path aliases, so this can be deferred.
- **pnpm workspace only** — Only pnpm workspace discovery is implemented for now. Workspace discovery must be behind a trait so npm/yarn backends can be added later without changing consumers.
- **Source-level `main` fields** — Libs declare `"main": "src/index.ts"`, pointing to source not compiled output. The resolver must handle this.
- **`workspace:*` only** — The target repo only uses `workspace:*` (not `workspace:^` or `workspace:~`). Support all three for completeness but prioritize `*`.
- **No store/CLI for initial loop** — The graph can be in-memory only. Persistent caching and the CLI binary are deferred.
- **Jest with ts-jest** — The target repo uses Jest with `ts-jest` transform. The integration must work with this setup and support both `--testPathPattern` (file) and `--testNamePattern` (symbol) filtering.

## Out of scope

- Rust language parsing/resolution
- TSX parsing (target repo has no `.tsx` files — but the tree-sitter grammar handles both, so this may come free)
- CommonJS `require`/`module.exports`
- tsconfig `paths`, `baseUrl`, project references
- npm/yarn workspace discovery (trait is prepared, only pnpm backend implemented)
- Store (persistent caching)
- CLI binary
- Vitest/ESLint adapters
- Content-hash caching (in-memory graph only for initial loop)

## Doc updates required

- `CLAUDE.md` — update architecture section as crates are scaffolded
- `docs/tech-strategy.md` — note TypeScript-first scope reduction for initial loop
- Update V1 scope boundary to include Jest adapter

## Verification

Clone the target repo at a pinned commit. Run the full pipeline:
1. Parse all ~787 TS files → zero parse errors
2. Resolve all workspace-internal imports → zero resolution errors
3. Build graph → valid DAG, no unexpected cycles
4. Compute affected set for `libs/logger` change → correct transitive closure
5. Jest integration scopes test run to affected files and test cases only

```bash
# Integration test verification
gh repo clone Personio-Internal/github -- --depth 1 tests/.repo-cache/target-repo
cargo xtask verify  # all plans pass
```
