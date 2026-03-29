# Plan: @file-scopr/jest preset with sequencer and watch plugin

## Context

The `@file-scopr/jest` package currently exports a `getAffectedTests()` utility function that users must manually wire into their test workflow. We want to make integration seamless: install the package, add `"preset": "@file-scopr/jest"` to Jest config, and affected-file scoping works automatically in both CI and watch mode.

**Decisions made:**
- Changed files detected automatically via **git merge-base diff** against the default branch
- Source files discovered from the project's **tsconfig.json** include/exclude patterns
- No manual config file required

## Architecture

```
packages/jest/src/
  index.ts                          # existing public API (unchanged)
  file-granularity.ts               # existing (unchanged)
  symbol-granularity.ts             # existing (unchanged)
  git.ts                            # NEW: git diff helpers
  discovery.ts                      # NEW: tsconfig-based file discovery
  sequencer.ts                      # NEW: custom TestSequencer
  watch-plugin.ts                   # NEW: watch mode plugin
  jest-preset.ts                    # NEW: preset config export
  __tests__/
    git.test.ts                     # NEW
    discovery.test.ts               # NEW
    sequencer.test.ts               # NEW
    watch-plugin.test.ts            # NEW
```

The preset bundles:
- `testSequencer` → custom sequencer that filters tests to affected files
- `watchPlugins` → watch plugin with `shouldRunTestSuite` hook

## Implementation tasks

### 1. `git.ts` — git merge-base diff

Pure functions that shell out to git:

- `getDefaultBranch(cwd): string` — detect `main` or `master` via `git remote show origin` or fallback heuristic
- `getMergeBase(cwd, branch): string` — `git merge-base HEAD <branch>`
- `getChangedFiles(cwd): string[]` — `git diff --name-only <merge-base>...HEAD` + uncommitted changes via `git diff --name-only HEAD`

All functions take `cwd` so they're testable. Use `child_process.execSync` for simplicity.

**Test file:** `__tests__/git.test.ts` — test with a real temp git repo (init, commit, branch, modify, verify diff output).

### 2. `discovery.ts` — tsconfig-based file discovery

- `discoverSourceFiles(cwd): string[]` — read `tsconfig.json`, resolve `include`/`exclude` globs, return absolute paths of matching `.ts`/`.tsx` files

Uses `ts.parseJsonConfigFileContent` from the TypeScript compiler API (already a dev dependency) or a lightweight glob approach.

**Test file:** `__tests__/discovery.test.ts` — test with temp directories containing a tsconfig.json and source files.

### 3. `sequencer.ts` — custom Jest TestSequencer

Extends `@jest/test-sequencer`'s default `Sequencer`:

```ts
class FileScoprSequencer extends Sequencer {
  async sort(tests: Test[]): Promise<Test[]> {
    // 1. Discover source files from tsconfig
    // 2. Get changed files from git merge-base diff
    // 3. Call getAffectedTests({ root, include, changedFiles })
    // 4. Filter `tests` to only those in affectedTestFiles
    // 5. Return filtered list (preserving default sort order for the rest)
  }
}
```

**Dependencies:** `@jest/test-sequencer` (peer dep on jest)

**Test file:** `__tests__/sequencer.test.ts` — unit test with mocked git/discovery/getAffectedTests, verify filtering behavior.

### 4. `watch-plugin.ts` — Jest watch plugin

Implements the Jest watch plugin interface:

```ts
class FileScoprWatchPlugin {
  apply(jestHooks) {
    jestHooks.shouldRunTestSuite(async (testSuiteInfo) => {
      // Use same logic as sequencer to determine if this suite is affected
      return isAffected(testSuiteInfo.testPath);
    });
  }
  getUsageInfo() {
    return { key: 's', prompt: 'filter by file-scopr affected files' };
  }
}
```

Shares the git + discovery logic with the sequencer. Cache the affected set per run to avoid recomputing for every suite.

**Test file:** `__tests__/watch-plugin.test.ts` — verify `shouldRunTestSuite` returns correct boolean, verify `getUsageInfo` shape.

### 5. `jest-preset.ts` — preset entry point

```ts
module.exports = {
  testSequencer: require.resolve('./sequencer'),
  watchPlugins: [require.resolve('./watch-plugin')],
};
```

Compiled to `dist/jest-preset.js`. Referenced from `package.json`:
```json
{
  "main": "dist/index.js",
  "exports": {
    ".": "./dist/index.js",
    "./jest-preset": "./dist/jest-preset.js",
    "./sequencer": "./dist/sequencer.js",
    "./watch-plugin": "./dist/watch-plugin.js"
  }
}
```

Jest resolves presets by looking for `jest-preset.js` at the package root or via the package's exports. We need a root-level `jest-preset.js` that re-exports:
```js
module.exports = require('./dist/jest-preset');
```

### 6. `package.json` updates

- Add `@jest/test-sequencer` as peer dependency
- Add `jest` as peer dependency
- Add `typescript` as dependency (for tsconfig parsing in discovery.ts) — or use a lighter glob approach
- Add export maps for sequencer, watch-plugin, jest-preset
- Add root-level `jest-preset.js` to `"files"` array

## User experience (end result)

```bash
npm install --save-dev @file-scopr/jest
```

```json
// jest.config.json
{
  "preset": "@file-scopr/jest"
}
```

That's it. Jest will automatically:
- Read tsconfig.json to discover source files
- Compute changed files via git merge-base diff
- Filter test runs to only affected tests
- In watch mode, re-filter on each run

## Verification

1. Run existing tests: `cd packages/jest && npm test` — all pass (no regressions)
2. Run new unit tests for each module
3. Manual integration test: create a temp project with jest + preset configured, verify only affected tests run
