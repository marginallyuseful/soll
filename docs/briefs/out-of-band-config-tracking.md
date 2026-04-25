# Out-of-Band Config Tracking for Bundler and Browser Test Selection

Static analysis of configuration files that affect bundler output and browser test behavior but are invisible to the import graph and chunk overlay. Tracks issue [#72](https://github.com/marginallyuseful/soll/issues/72), stacked on PR [#67](https://github.com/marginallyuseful/soll/pull/67).

## Problem

The chunk overlay system (PR #67) bridges the import-graph gap for browser tests: `source → chunk → test`. But many files that change chunk output or test behavior sit outside both the import graph and the chunk overlay. Changing these files produces no test selection — a silent under-selection bug.

Examples:
- Editing `vite.config.ts` changes bundling, aliases, plugins, minification — every chunk is potentially different, but `soll affected` reports nothing.
- Editing `tsconfig.json` changes path resolution and compiler options — source files governed by that tsconfig compile differently, but no edge exists.
- Editing `postcss.config.js` or `tailwind.config.js` changes the CSS pipeline — CSS output changes, but chunks don't know about these files.
- Editing `playwright.config.ts` changes browsers, viewports, timeouts, projects — every test may behave differently, but no edge exists.

## Scope

P0 and P1 items from issue #72. Environment files (`.env*`) are deferred.

### In scope

**Vite provision gaps (files that change chunk output):**
- `vite.config.*` (P0) — controls bundling, plugins, aliases, chunk splitting
- `tsconfig.json` / `tsconfig.*.json` (P0) — path aliases, module resolution, compiler options
- `postcss.config.*` (P1) — CSS transformation pipeline
- `tailwind.config.*` (P1) — CSS class generation, theme, plugins

**Playwright provision gaps (files that change test behavior):**
- `playwright.config.*` (P0) — browsers, viewport, baseURL, timeouts, projects
- `globalSetup` / `globalTeardown` files (P0) — DB seeding, auth state, server startup
- `webServer.command` script (P1) — the dev server tests connect to

### Out of scope

- Environment files (`.env*`) — deferred
- `package.json` / lockfiles (P2) — partially handled by existing `changed_packages` + `external_imported_by`
- `.swcrc` / `babel.config.*` (P2) — conditional, niche
- Visual regression baselines (P2) — different mechanism (filesystem convention)
- `public/` assets, `.nvmrc`, Docker, monorepo workspace config (P3) — rare edge cases

## Decisions

### 1. Static discovery, not runtime data

All config files are discovered statically by well-known filename patterns during fact collection. No data is extracted from Vite's `resolvedConfig` at runtime or from Playwright's `testInfo` at runtime. This follows soll's core principle: CI value comes from deciding what to run *before* running it.

### 2. Collector + reducer pairs per config family

Four families, each with a dedicated fact collector and graph reducer:

| # | Family | Collector | Reducer | Gate |
|---|--------|-----------|---------|------|
| 1 | Vite config | `ViteConfigCollector` | `ViteConfigReducer` | `bundler` |
| 2 | Tsconfig dependency | `TsconfigDepCollector` | `TsconfigDepReducer` | `tsconfig_deps` (follows `tsconfig_paths`) |
| 3 | CSS pipeline | `CssPipelineCollector` | `CssPipelineReducer` | `bundler` |
| 4 | Playwright config | `PlaywrightConfigCollector` | `PlaywrightConfigReducer` | `browser-test` |

This follows the jest/bun config pattern (`JestConfigCollector`/`JestConfigReducer`, `BunConfigCollector`/`BunConfigReducer`). Each pair is independently testable and toggleable. The collector/reducer split leaves room for incremental parsing enrichment — initially collectors discover by convention, later they can extract static data (aliases, plugin lists, globalSetup paths) via tree-sitter.

### 3. Blanket edges for broad configs, scoped edges for tsconfig

- **Vite config, CSS pipeline, Playwright config**: blanket edges. Changing `vite.config.ts` genuinely affects all chunks. Changing `playwright.config.ts` genuinely affects all tests. Over-selection is not a concern — the blast radius is real.
- **Tsconfig**: scoped edges. Different source files can be governed by different tsconfigs in a monorepo. `packages/a/tsconfig.json` changing should not affect files under `packages/b/`.

### 4. Two PRs stacked on PR #67

- **PR A**: Vite-side (families 1–3: vite config, tsconfig dependency, CSS pipeline)
- **PR B**: Playwright-side (family 4: playwright config)

Both branch off the `browser-test-selection-dx-plan` branch from PR #67.

### 5. No new edge kind

All edges use `EdgeKind::Resolved`. The BFS traversal for affected-set computation is edge-kind-agnostic. The annotation on the config file *node* (from the collector) distinguishes config files from source files — no annotation on the edge is needed.

## Design

### Family 1: Vite Config

#### `ViteConfigCollector` (`crates/facts/src/custom/vite_config.rs`)

Discovers files matching `vite.config.{ts,js,mjs,mts,cjs,cts}` by filename convention. Annotates with `vite_config` annotation key (marker, value `"vite_config"`).

Initial version: marker annotation only. Future enrichment: tree-sitter extraction of `resolve.alias`, `plugins` list, `build.rollupOptions` for finer-grained edges.

#### `ViteConfigReducer` (`crates/graph/src/reducer/builtins/vite_config.rs`)

Finds all nodes with `vite_config` annotation. Finds all chunk nodes (via `CHUNK_KIND_KEY`). Adds `chunk → vite.config` edge for each chunk. No-op when no chunk nodes exist.

**Pipeline position**: after `BundlerReducer` (step 9c).
**Gate**: `analysis.bundler` provision.

#### Affected-set behavior

```
Change: vite.config.ts
  BFS reverse: vite.config.ts ← chunk_A, chunk_B (chunk→config edges)
               chunk_A ← test_1.spec.ts (test→chunk edges)
               chunk_B ← test_2.spec.ts
  Result: all chunks + all browser tests
```

### Family 2: Tsconfig Dependency

#### `TsconfigDepCollector` (`crates/facts/src/custom/tsconfig_dep.rs`)

Discovers `tsconfig.json` and `tsconfig.*.json` files. Parses them as JSON (lightweight — reuses existing parsing from `soll_resolver::tsconfig`). Annotates with `tsconfig_dep` key carrying the parsed config (extends chain, compilerOptions summary).

Follows `extends` chains: if `tsconfig.json` has `"extends": "./tsconfig.base.json"`, the collector annotates both files. The extends target is stored in the annotation so the reducer can wire the chain.

#### `TsconfigDepReducer` (`crates/graph/src/reducer/builtins/tsconfig_dep.rs`)

For each source file in the graph, uses `TsconfigStore::paths_for_file()` (already cached in `ReducerCache` by `TsconfigPathsReducer`) to find the governing tsconfig. Adds `source_file → tsconfig.json` edge.

For extends chains: adds `tsconfig.json → tsconfig.base.json` edge. This way, changing the base config propagates through the child tsconfig to all governed source files.

**Pipeline position**: after `TsconfigPathsReducer` (step 8b). Reuses the `TsconfigStore` already populated at step 8 — no double parsing.
**Gate**: `analysis.tsconfig_deps` (default: follows `resolve.tsconfig_paths`).

#### Affected-set behavior

```
Change: tsconfig.json (root, single-project)
  BFS reverse: tsconfig.json ← src/utils.ts, src/app.tsx (source→tsconfig edges)
               src/utils.ts ← chunk_A (chunk→source edges)
               src/utils.ts ← unit.test.ts (import edges)
  Result: governed source files + their chunks + their tests

Change: packages/b/tsconfig.json (monorepo)
  BFS reverse: only files under packages/b/
  Result: scoped — packages/a/ unaffected

Change: tsconfig.base.json (extended by tsconfig.json)
  BFS reverse: tsconfig.base.json ← tsconfig.json (extends edge)
               tsconfig.json ← src/utils.ts, src/app.tsx
  Result: propagates through the extends chain
```

### Family 3: CSS Pipeline

#### `CssPipelineCollector` (`crates/facts/src/custom/css_pipeline.rs`)

Discovers `postcss.config.{js,cjs,mjs,ts,cts,mts}` and `tailwind.config.{js,cjs,mjs,ts,cts,mts}`. Annotates with `css_pipeline_config` marker.

#### `CssPipelineReducer` (`crates/graph/src/reducer/builtins/css_pipeline.rs`)

Finds all `css_pipeline_config` nodes. Adds `chunk → config` edges for all chunk nodes. Conservative — all chunks, not just CSS-containing ones — because tailwind classes can appear in any JSX file's className strings and postcss plugins can affect any imported CSS.

**Pipeline position**: after `BundlerReducer` (step 9d).
**Gate**: `analysis.bundler` provision.

#### Affected-set behavior

```
Change: postcss.config.js
  BFS reverse: postcss.config.js ← all chunks ← all browser tests
  Result: same as vite.config — full re-bundle signal
```

### Family 4: Playwright Config

#### `PlaywrightConfigCollector` (`crates/facts/src/custom/playwright_config.rs`)

Discovers `playwright.config.{ts,js,mjs,mts}`. Annotates with `playwright_config` marker.

Also scans for well-known setup/teardown filenames by convention: `global-setup.{ts,js}`, `global-teardown.{ts,js}`, `playwright-global-setup.{ts,js}`. Annotates these with `playwright_setup` marker.

Future enrichment: tree-sitter extraction of `globalSetup`/`globalTeardown` paths, `webServer.command` script, `projects[].testDir` from the config file.

#### `PlaywrightConfigReducer` (`crates/graph/src/reducer/builtins/playwright_config.rs`)

Finds all `playwright_config` and `playwright_setup` nodes. Finds all test nodes (those with browser-test edges from `BrowserTestReducer`). Adds `test → config` and `test → setup` edges.

**Pipeline position**: after `BrowserTestReducer` (step 9f).
**Gate**: `analysis.browser_test` provision.

#### Affected-set behavior

```
Change: playwright.config.ts
  BFS reverse: playwright.config.ts ← test_1.spec.ts, test_2.spec.ts
  Result: all browser tests, but NOT chunks or source files
  Meaning: re-run all tests, no need to re-bundle

Change: global-setup.ts
  BFS reverse: global-setup.ts ← test_1.spec.ts, test_2.spec.ts
  Result: all browser tests
```

## Crate placement

All code lives in existing crates — no new crates needed.

| Component | Location |
|-----------|----------|
| Collectors | `crates/facts/src/custom/{vite_config,tsconfig_dep,css_pipeline,playwright_config}.rs` |
| Reducers | `crates/graph/src/reducer/builtins/{vite_config,tsconfig_dep,css_pipeline,playwright_config}.rs` |
| Annotation keys | `crates/core/src/annotations.rs` |
| Config flags | `crates/core/src/config.rs` — `analysis.{bundler_config,tsconfig_deps,browser_test_config}` |

## Pipeline position

Extends the ordering in `compose_pipeline`:

```
 8.  Core: TsconfigPathsReducer (existing)
 8b. Core: TsconfigDepReducer (new — reuses TsconfigStore from step 8)
 9.  Plugin graph reducers (Jest/Vitest/Bun config wiring)
 9b. Core: BundlerReducer (existing)
 9c. Core: ViteConfigReducer (new — needs chunk nodes from 9b)
 9d. Core: CssPipelineReducer (new — needs chunk nodes from 9b)
 9e. Core: BrowserTestReducer (existing)
 9f. Core: PlaywrightConfigReducer (new — needs test nodes from 9e)
10.  Core: BarrelClassifierReducer (existing)
```

## Config flags

```toml
# soll.toml
[analysis]
# Gates ViteConfigReducer and CssPipelineReducer.
# Default: follows `analysis.bundler`.
bundler_config = true

# Gates TsconfigDepReducer.
# Default: follows `resolve.tsconfig_paths`.
tsconfig_deps = true

# Gates PlaywrightConfigReducer.
# Default: follows `analysis.browser_test`.
browser_test_config = true
```

## Testing

### Collector tests (`crates/facts/tests/`)

- **Discovery**: collector finds `vite.config.ts` in a fixture, annotates it; ignores unrelated files
- **No-match**: collector returns empty annotations for non-config files
- **Multiple configs**: monorepo with `packages/a/vite.config.ts` and `packages/b/vite.config.ts` — both discovered independently
- **Tsconfig extends chain**: `tsconfig.json` extending `tsconfig.base.json` — both annotated
- **CSS pipeline**: discovers both `postcss.config.js` and `tailwind.config.ts` independently
- **Playwright conventions**: discovers `playwright.config.ts` and `global-setup.ts`

### Reducer tests (`crates/graph/tests/`)

- **Vite config**: graph with 2 chunk nodes + vite.config node → reducer adds 2 edges. Verify `affected({vite.config.ts})` returns both chunks.
- **Vite config absent**: graph with chunks but no vite.config node → reducer is a no-op
- **Tsconfig scoped**: graph with files governed by different tsconfigs → each file edges to its own tsconfig
- **Tsconfig extends**: `source → tsconfig.json → tsconfig.base.json` chain. Changing `tsconfig.base.json` affects sources governed by child tsconfig.
- **CSS pipeline**: graph with chunks + postcss.config node → all chunks get edges
- **Playwright config**: graph with test nodes + playwright.config node → all tests get edges. Changing config affects tests but not chunks.
- **Playwright setup**: globalSetup/globalTeardown nodes → all tests get edges
- **No provision**: when `bundler` provision is off, `ViteConfigReducer` does not run

### Integration tests (`crates/integration-tests/`)

End-to-end fixture project with vite.config.ts, tsconfig.json, postcss.config.js, playwright.config.ts, source files, and chunk nodes. Run `soll affected --changed <config>` for each config type and verify correct affected set.

## Future work

- **Environment files** (`.env*`): conservative all-chunks / all-tests invalidation when env files change
- **Tree-sitter enrichment**: extract static data from vite.config (aliases, plugins), playwright.config (globalSetup paths, webServer.command), postcss.config (plugin list) for finer-grained edges
- **CSS chunk scoping**: once chunks carry a "contains CSS" annotation, `CssPipelineReducer` can scope edges to CSS-containing chunks only
- **Framework meta-configs**: `nuxt.config.ts`, `next.config.js` treated as equivalent to vite.config for their framework
- **P2+ items**: lockfile→chunk edges, visual baselines, transpiler configs, `.nvmrc`, Docker
