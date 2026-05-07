# soll ESLint Plugin Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship `@marginallyuseful/soll-eslint-plugin` v1 with a single autofixable rule, `prefer-root-relative-imports`, that rewrites every local import (anything resolving to a file inside the workspace) to `<prefix><root-relative-path>` form (`-/` by default), using napi `getGraph` as the resolver source of truth.

**Architecture:** A new workspace package at `packages/eslint-plugin/`, mirroring the layout of `@marginallyuseful/soll-jest` etc. The plugin loads `@marginallyuseful/soll-native` directly. A module-scoped `Soll` instance is reused across rule invocations; on every per-file rule visit, the rule calls `instance.getGraph({ extras: [currentRel] })` unconditionally and matches AST string literals against the file's `imports[]` edges. No JS-side caching of entries — correctness over speculative perf.

**Tech Stack:** ESLint v9 (flat-config), TypeScript 5, `@marginallyuseful/soll-native` (workspace), `@marginallyuseful/soll-build-tools` (workspace; `soll-build` CLI for dual ESM/CJS output), `bun:test` as runner, `RuleTester` from `eslint`, `@typescript-eslint/parser` as a dev-dep for TS-syntax fixtures.

**Spec:** [`docs/superpowers/specs/2026-05-07-soll-plugin-eslint-design.md`](../specs/2026-05-07-soll-plugin-eslint-design.md)

---

## Plan-time refinements vs spec

Two refinements made at planning time. Both are honoured by the rule's outward behaviour described in the spec; only internal mechanics change.

1. **`Soll` constructor uses `include: [currentRel]`, not `include: []`.**
   The spec said `new Soll({ root, include: [] })` (auto-discover the entire workspace via git). The lint use case only needs the current file's reachable subgraph: parse one file, resolve its imports, return the per-file entry. `include: [currentRel]` produces exactly that, much faster, and side-steps the "fixture must have a populated git index" problem. The graph-access flow becomes:
   ```ts
   instance ??= new Soll({ root, include: [currentRel] });
   const entries = instance.getGraph({ extras: [currentRel] });
   ```
   Subsequent visits across other files still re-use `instance` (warm napi state) and add their files via `extras`.

2. **Fixtures get a minimal `.git/HEAD` so `getGitRoot` finds the fixture root** rather than the soll repo's git root. This isolates each fixture from the surrounding repo and gives the rule a deterministic root for autofix output. One line: `ref: refs/heads/main\n`.

---

## File structure

### New: `packages/eslint-plugin/`

| File | Responsibility |
|------|---------------|
| `package.json` | Manifest. Name `@marginallyuseful/soll-eslint-plugin`. Dual-format dist via `soll-build`. Direct dep on `@marginallyuseful/soll-native`. Peer dep `eslint >= 9`. |
| `tsconfig.json` | Extends `tsconfig.base.json`. `paths: { "-/*": ["../../*"] }` to match siblings. `bun-types` for tests. |
| `README.md` | Public docs: installation, flat-config example, rule docs, options, FAQ. |
| `src/index.ts` | Plugin object + `recommended` flat-config preset. Default export. |
| `src/graph.ts` | Module-scoped `Soll` state and `getEntryForFile(absPath) → FileEntry | null`. |
| `src/rules/prefer-root-relative-imports.ts` | The rule: meta, schema, AST visitor, autofix. |
| `src/__tests__/index.test.ts` | Plugin object shape smoke test. |
| `src/__tests__/graph.test.ts` | Graph helper unit tests against the fixture below. |
| `src/__tests__/prefer-root-relative-imports.test.ts` | `RuleTester` suite covering every spec scenario. |
| `src/__tests__/smoke.test.ts` | End-to-end: programmatic ESLint runs over a fixture. |
| `__fixtures__/basic/.git/HEAD` | `ref: refs/heads/main\n` — makes `getGitRoot` stop here. |
| `__fixtures__/basic/package.json` | Minimal manifest with `{ "name": "basic-fixture", "private": true }`. |
| `__fixtures__/basic/tsconfig.json` | Extends not needed; just `{ "compilerOptions": { "paths": { "-/*": ["./*"] } } }`. |
| `__fixtures__/basic/src/index.ts` | Imports `./helper.ts` and `./util.ts`. |
| `__fixtures__/basic/src/helper.ts` | Trivial export. |
| `__fixtures__/basic/src/util.ts` | Trivial export. |
| `__fixtures__/already-correct/.git/HEAD` | (same content) |
| `__fixtures__/already-correct/package.json` | (same shape) |
| `__fixtures__/already-correct/tsconfig.json` | (same shape) |
| `__fixtures__/already-correct/src/a.ts` | Imports `-/src/b.ts` correctly. |
| `__fixtures__/already-correct/src/b.ts` | Trivial export. |
| `__fixtures__/external/.git/HEAD` | (same content) |
| `__fixtures__/external/package.json` | (same shape) |
| `__fixtures__/external/tsconfig.json` | (same shape) |
| `__fixtures__/external/node_modules/some-pkg/package.json` | `{ "name": "some-pkg", "main": "index.js" }`. |
| `__fixtures__/external/node_modules/some-pkg/index.js` | `module.exports = {};` |
| `__fixtures__/external/src/main.ts` | Imports `some-pkg`. |
| `__fixtures__/unresolved/.git/HEAD` | (same content) |
| `__fixtures__/unresolved/package.json` | (same shape) |
| `__fixtures__/unresolved/tsconfig.json` | (same shape) |
| `__fixtures__/unresolved/src/main.ts` | Imports `./does-not-exist.ts`. |
| `__fixtures__/cjs/.git/HEAD` | (same content) |
| `__fixtures__/cjs/package.json` | (same shape) |
| `__fixtures__/cjs/tsconfig.json` | (same shape) |
| `__fixtures__/cjs/src/main.cjs` | `require("./helper.cjs")`. |
| `__fixtures__/cjs/src/helper.cjs` | Trivial export. |
| `__fixtures__/dynamic/.git/HEAD` | (same content) |
| `__fixtures__/dynamic/package.json` | (same shape) |
| `__fixtures__/dynamic/tsconfig.json` | (same shape) |
| `__fixtures__/dynamic/src/main.ts` | Has `import("./helper.ts")` and `import(varName)`. |
| `__fixtures__/dynamic/src/helper.ts` | Trivial export. |
| `__fixtures__/custom-prefix/` | Same shape as `basic/` but the test passes `prefix: "~/"`. Reuses `basic/` source files; no separate fixture. |
| `__fixtures__/workspace-package-name/.git/HEAD` | (same content) |
| `__fixtures__/workspace-package-name/package.json` | Workspaces declared: `{ "workspaces": ["packages/*"] }`. |
| `__fixtures__/workspace-package-name/tsconfig.json` | (same shape) |
| `__fixtures__/workspace-package-name/packages/sibling/package.json` | `{ "name": "@scope/sibling", "main": "src/index.ts" }`. |
| `__fixtures__/workspace-package-name/packages/sibling/src/index.ts` | Trivial export. |
| `__fixtures__/workspace-package-name/packages/main/package.json` | `{ "name": "@scope/main" }`. |
| `__fixtures__/workspace-package-name/packages/main/src/index.ts` | `import x from "@scope/sibling";` |

### Modified

| File | Change |
|------|--------|
| Root `package.json` | Add `eslint`, `@typescript-eslint/parser`, and `@marginallyuseful/soll-eslint-plugin` (workspace) to devDependencies. Add `lint` and `lint:fix` scripts. |
| Root `eslint.config.mjs` (new) | Flat config that imports the plugin, registers it under namespace `soll`, turns on the rule. Excludes `dist/`, `target/`, `node_modules/`, `__fixtures__/`, `.git/`. |

### Out of scope for this plan

- Hooking the lint step into `cargo xtask verify`. Follow-up after the dogfood pass confirms no blockers. (The CLAUDE.md verify chain runs `format:check`, `build`, `typecheck`, `test` in parallel; lint can be added there in a separate PR.)
- Publishing to npm. The package's `private` flag stays `false` from day one (consumers will install once it's released), but the actual publish workflow is separate.

---

## Tasks

### Task 1: Bootstrap the `@marginallyuseful/soll-eslint-plugin` package

Create the package skeleton with a single smoke test that asserts the default export's shape — but with no rule yet.

**Files:**
- Create: `packages/eslint-plugin/package.json`
- Create: `packages/eslint-plugin/tsconfig.json`
- Create: `packages/eslint-plugin/README.md`
- Create: `packages/eslint-plugin/src/index.ts`
- Create: `packages/eslint-plugin/src/__tests__/index.test.ts`

- [ ] **Step 1: Create `packages/eslint-plugin/package.json`**

```json
{
  "name": "@marginallyuseful/soll-eslint-plugin",
  "version": "0.1.0",
  "description": "ESLint plugin for soll — enforces workspace-root-relative import paths",
  "type": "module",
  "main": "./dist/index.cjs",
  "module": "./dist/index.js",
  "types": "./dist/index.d.ts",
  "exports": {
    ".": {
      "import": {
        "types": "./dist/index.d.ts",
        "default": "./dist/index.js"
      },
      "require": {
        "types": "./dist/index.d.cts",
        "default": "./dist/index.cjs"
      }
    }
  },
  "files": ["dist"],
  "scripts": {
    "build": "soll-build",
    "test": "bun test",
    "typecheck": "tsc --noEmit"
  },
  "dependencies": {
    "@marginallyuseful/soll-native": "workspace:*"
  },
  "peerDependencies": {
    "eslint": ">=9.0.0"
  },
  "devDependencies": {
    "@marginallyuseful/soll-build-tools": "workspace:*",
    "@types/eslint": "^9.0.0",
    "@types/node": "^20.0.0",
    "@typescript-eslint/parser": "^8.0.0",
    "eslint": "^9.0.0",
    "typescript": "^5.0.0"
  },
  "build": {
    "files": [
      "src/index.ts",
      "src/graph.ts",
      "src/rules/prefer-root-relative-imports.ts"
    ]
  }
}
```

- [ ] **Step 2: Create `packages/eslint-plugin/tsconfig.json`**

```json
{
  "extends": "../../tsconfig.base.json",
  "compilerOptions": {
    "target": "ESNext",
    "module": "ESNext",
    "moduleResolution": "bundler",
    "types": ["bun-types"],
    "outDir": "dist",
    "declaration": true,
    "noEmit": true,
    "isolatedDeclarations": true,
    "allowImportingTsExtensions": true,
    "strict": true,
    "esModuleInterop": true,
    "skipLibCheck": true,
    "paths": {
      "-/*": ["../../*"]
    }
  },
  "include": ["src"]
}
```

- [ ] **Step 3: Create `packages/eslint-plugin/README.md`**

```markdown
# @marginallyuseful/soll-eslint-plugin

ESLint plugin for soll. Enforces workspace-root-relative imports of the form
`<prefix><root-relative-path>` (default `-/`) for every local import — anything
that resolves to a file inside the workspace.

## Install

```sh
npm install -D @marginallyuseful/soll-eslint-plugin
# or: bun add -D @marginallyuseful/soll-eslint-plugin
```

The plugin depends on `@marginallyuseful/soll-native`. Platform-specific binaries
are distributed as optional dependencies; reinstall your package manager's
lockfile to ensure the right binary is fetched for your platform.

## Usage (flat config)

```js
// eslint.config.mjs
import sollPlugin from "@marginallyuseful/soll-eslint-plugin";

export default [
  {
    plugins: { soll: sollPlugin },
    rules: {
      "soll/prefer-root-relative-imports": "error",
    },
  },
];
```

Or use the bundled preset:

```js
import sollPlugin from "@marginallyuseful/soll-eslint-plugin";

export default [
  { plugins: { soll: sollPlugin } },
  ...sollPlugin.configs.recommended,
];
```

## Rule: `soll/prefer-root-relative-imports`

Reports any local import whose specifier doesn't equal `<prefix><resolved-root-relative-path>`. Fully autofixable. See the design spec for full semantics.

### Options

```ts
type Options = {
  prefix?: string;                  // default: "-/"
  unresolved?: "skip" | "report";   // default: "skip"
};
```
```

- [ ] **Step 4: Create the empty plugin entry point at `packages/eslint-plugin/src/index.ts`**

```ts
/**
 * @marginallyuseful/soll-eslint-plugin
 *
 * ESLint plugin enforcing workspace-root-relative imports.
 */

import type { ESLint, Linter } from "eslint";

const meta = {
  name: "@marginallyuseful/soll-eslint-plugin",
  version: "0.1.0",
} as const;

const plugin: ESLint.Plugin = {
  meta,
  rules: {},
  configs: {},
};

export default plugin;
```

- [ ] **Step 5: Write the smoke test at `packages/eslint-plugin/src/__tests__/index.test.ts`**

```ts
import { describe, test, expect } from "bun:test";
import plugin from "../index.ts";

describe("plugin shape", () => {
  test("exports a meta object with name and version", () => {
    expect(plugin.meta).toBeDefined();
    expect(plugin.meta?.name).toBe("@marginallyuseful/soll-eslint-plugin");
    expect(typeof plugin.meta?.version).toBe("string");
  });

  test("exports rules and configs records", () => {
    expect(plugin.rules).toBeDefined();
    expect(plugin.configs).toBeDefined();
  });
});
```

- [ ] **Step 6: Install workspace deps**

Run from the repo root: `bun install`

Expected: bun resolves the new workspace package and writes the lockfile.

- [ ] **Step 7: Run the smoke test**

Run: `bun test --filter @marginallyuseful/soll-eslint-plugin`
Expected: 2 tests pass.

- [ ] **Step 8: Run typecheck**

Run: `bun run --filter @marginallyuseful/soll-eslint-plugin typecheck`
Expected: no errors.

- [ ] **Step 9: Run formatter and commit**

```bash
bun run format
git add packages/eslint-plugin/ package.json bun.lock
git commit -m "feat(eslint-plugin): bootstrap @marginallyuseful/soll-eslint-plugin package"
```

---

### Task 2: Build the graph-access helper

Implement `src/graph.ts` with `getEntryForFile(absPath)` against a real fixture workspace. TDD.

**Files:**
- Create: `packages/eslint-plugin/__fixtures__/basic/.git/HEAD`
- Create: `packages/eslint-plugin/__fixtures__/basic/package.json`
- Create: `packages/eslint-plugin/__fixtures__/basic/tsconfig.json`
- Create: `packages/eslint-plugin/__fixtures__/basic/src/index.ts`
- Create: `packages/eslint-plugin/__fixtures__/basic/src/helper.ts`
- Create: `packages/eslint-plugin/__fixtures__/basic/src/util.ts`
- Create: `packages/eslint-plugin/src/__tests__/graph.test.ts`
- Create: `packages/eslint-plugin/src/graph.ts`

- [ ] **Step 1: Create the fixture's `.git/HEAD` marker**

Write `packages/eslint-plugin/__fixtures__/basic/.git/HEAD`:

```
ref: refs/heads/main
```

This is the only file `getGitRoot` needs in the directory tree to consider it a git root.

- [ ] **Step 2: Create the fixture manifest at `packages/eslint-plugin/__fixtures__/basic/package.json`**

```json
{
  "name": "basic-fixture",
  "private": true,
  "version": "0.0.0"
}
```

- [ ] **Step 3: Create the fixture tsconfig at `packages/eslint-plugin/__fixtures__/basic/tsconfig.json`**

```json
{
  "compilerOptions": {
    "moduleResolution": "bundler",
    "allowImportingTsExtensions": true,
    "paths": {
      "-/*": ["./*"]
    }
  }
}
```

- [ ] **Step 4: Create three source files in the fixture**

`packages/eslint-plugin/__fixtures__/basic/src/index.ts`:

```ts
import { helper } from "./helper.ts";
import { util } from "./util.ts";
export const value = helper(util);
```

`packages/eslint-plugin/__fixtures__/basic/src/helper.ts`:

```ts
export function helper(x: number): number {
  return x + 1;
}
```

`packages/eslint-plugin/__fixtures__/basic/src/util.ts`:

```ts
export const util = 1;
```

- [ ] **Step 5: Write the failing test at `packages/eslint-plugin/src/__tests__/graph.test.ts`**

```ts
import { describe, test, expect, beforeEach } from "bun:test";
import { resolve } from "node:path";
import { getEntryForFile, _resetState } from "../graph.ts";

const FIXTURE_ROOT = resolve(import.meta.dirname, "../../__fixtures__/basic");
const INDEX = resolve(FIXTURE_ROOT, "src/index.ts");
const HELPER = resolve(FIXTURE_ROOT, "src/helper.ts");
const OUTSIDE = resolve(FIXTURE_ROOT, "..", "..", "..", "..", "package.json");

describe("getEntryForFile", () => {
  beforeEach(() => _resetState());

  test("returns the entry for a file inside the workspace", () => {
    const entry = getEntryForFile(INDEX);
    expect(entry).not.toBeNull();
    expect(entry?.path).toBe("src/index.ts");
    expect(entry?.imports.map((e) => e.rawSpecifier)).toEqual([
      "./helper.ts",
      "./util.ts",
    ]);
  });

  test("returns the entry for a sibling file via cached instance", () => {
    getEntryForFile(INDEX);
    const entry = getEntryForFile(HELPER);
    expect(entry?.path).toBe("src/helper.ts");
  });

  test("returns null for a file outside any git root or with no Soll match", () => {
    const entry = getEntryForFile(OUTSIDE);
    expect(entry).toBeNull();
  });
});
```

- [ ] **Step 6: Run the test to verify it fails**

Run: `bun test packages/eslint-plugin/src/__tests__/graph.test.ts`
Expected: FAIL — module `../graph.ts` does not exist.

- [ ] **Step 7: Implement `packages/eslint-plugin/src/graph.ts`**

```ts
/**
 * Module-scoped graph access for the ESLint plugin.
 *
 * The Soll napi instance is reused across rule invocations so napi-side
 * state stays warm. The JS-side view of the graph is *not* cached — every
 * call to `getEntryForFile` re-invokes `getGraph({ extras })` so lint
 * results reflect the file's current on-disk content.
 */

import { dirname } from "node:path";
import { Soll, getGitRoot, type FileEntry, type SollInstance } from "@marginallyuseful/soll-native";

type State = {
  root: string;
  instance: SollInstance;
};

let state: State | null = null;

/**
 * Returns the soll graph entry for an absolute file path, or `null` when
 * the file is outside any reachable workspace root or soll has no record
 * of it.
 *
 * Always calls `getGraph({ extras: [rel] })` — see "Why no JS-side cache"
 * in the design doc.
 */
export function getEntryForFile(absPath: string): FileEntry | null {
  let root: string;
  try {
    root = getGitRoot(dirname(absPath));
  } catch {
    return null;
  }

  if (!state || state.root !== root) {
    const rel = toRootRelative(absPath, root);
    if (rel === null) return null;
    state = { root, instance: new Soll({ root, include: [rel] }) };
  }

  const rel = toRootRelative(absPath, root);
  if (rel === null) return null;

  const entries = state.instance.getGraph([rel]);
  return entries.find((e) => e.path === rel) ?? null;
}

/**
 * Returns the workspace root absolute path the cached Soll instance is
 * keyed on, or `null` when no instance has been built yet.
 *
 * Used by the rule to construct autofix output relative to the same root
 * the entry's `to` field is rooted at.
 */
export function currentRoot(): string | null {
  return state?.root ?? null;
}

/**
 * Test-only: drop the cached instance so each test starts fresh.
 */
export function _resetState(): void {
  state = null;
}

function toRootRelative(absPath: string, root: string): string | null {
  const normRoot = root.split("\\").join("/");
  const norm = absPath.split("\\").join("/");
  if (norm === normRoot) return "";
  if (!norm.startsWith(normRoot + "/")) return null;
  return norm.slice(normRoot.length + 1);
}
```

- [ ] **Step 8: Run the test to verify it passes**

Run: `bun test packages/eslint-plugin/src/__tests__/graph.test.ts`
Expected: 3 tests pass. The first call to `getEntryForFile(INDEX)` builds a `Soll` instance scoped to `src/index.ts`; the second call hits the cached instance and asks `getGraph` to add `src/helper.ts` via `extras`.

- [ ] **Step 9: Run typecheck**

Run: `bun run --filter @marginallyuseful/soll-eslint-plugin typecheck`
Expected: no errors.

- [ ] **Step 10: Format and commit**

```bash
bun run format
git add packages/eslint-plugin/__fixtures__/basic/ packages/eslint-plugin/src/graph.ts packages/eslint-plugin/src/__tests__/graph.test.ts
git commit -m "feat(eslint-plugin): add graph access helper backed by napi getGraph"
```

---

### Task 3: Rule scaffold + register in plugin + RuleTester wired

Add the rule with empty `create()` (no diagnostics yet), register it in the plugin, and stand up `RuleTester` so tests can run. The rule now exists but reports nothing.

**Files:**
- Create: `packages/eslint-plugin/src/rules/prefer-root-relative-imports.ts`
- Create: `packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`
- Modify: `packages/eslint-plugin/src/index.ts`

- [ ] **Step 1: Create the rule scaffold at `packages/eslint-plugin/src/rules/prefer-root-relative-imports.ts`**

```ts
/**
 * `soll/prefer-root-relative-imports` — enforces that local imports use the
 * workspace-root-relative form `<prefix><root-relative-path>`.
 *
 * Looks up the current file's entry via the napi-backed graph helper and
 * compares each import literal against the matching edge's resolved `to`.
 */

import type { Rule } from "eslint";

type Options = {
  prefix: string;
  unresolved: "skip" | "report";
};

const DEFAULT_OPTIONS: Options = {
  prefix: "-/",
  unresolved: "skip",
};

const rule: Rule.RuleModule = {
  meta: {
    type: "problem",
    docs: {
      description:
        "Enforce workspace-root-relative imports of the form `<prefix><root-relative-path>`.",
      recommended: true,
    },
    fixable: "code",
    schema: [
      {
        type: "object",
        additionalProperties: false,
        properties: {
          prefix: { type: "string", minLength: 1 },
          unresolved: { type: "string", enum: ["skip", "report"] },
        },
      },
    ],
    messages: {
      "prefer-prefix":
        'Local import should use the workspace-root-relative form ("{{prefix}}{{resolved}}") rather than "{{actual}}".',
      unresolved:
        'soll could not resolve "{{actual}}". The plugin can\'t auto-rewrite to the root-relative form.',
    },
  },

  create() {
    return {};
  },
};

export { rule, DEFAULT_OPTIONS, type Options };
export default rule;
```

- [ ] **Step 2: Wire the rule into the plugin at `packages/eslint-plugin/src/index.ts`**

Replace the existing file contents with:

```ts
/**
 * @marginallyuseful/soll-eslint-plugin
 *
 * ESLint plugin enforcing workspace-root-relative imports.
 */

import type { ESLint, Linter } from "eslint";
import preferRootRelativeImports from "./rules/prefer-root-relative-imports.ts";

const meta = {
  name: "@marginallyuseful/soll-eslint-plugin",
  version: "0.1.0",
} as const;

const recommended: Linter.Config[] = [
  {
    rules: {
      "soll/prefer-root-relative-imports": "error",
    },
  },
];

const plugin: ESLint.Plugin = {
  meta,
  rules: {
    "prefer-root-relative-imports": preferRootRelativeImports,
  },
  configs: {
    recommended,
  },
};

export { preferRootRelativeImports, recommended };
export default plugin;
```

- [ ] **Step 3: Write a placeholder RuleTester suite at `packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`**

```ts
import { describe, it } from "bun:test";
import { RuleTester } from "eslint";
import { resolve } from "node:path";
import rule from "../rules/prefer-root-relative-imports.ts";
import { _resetState } from "../graph.ts";

// RuleTester needs `describe`/`it` injected from the test runner.
RuleTester.describe = describe;
RuleTester.it = it;

const FIXTURES = resolve(import.meta.dirname, "../../__fixtures__");

const tester = new RuleTester({
  languageOptions: {
    ecmaVersion: "latest",
    sourceType: "module",
  },
});

describe("prefer-root-relative-imports — scaffold", () => {
  // Every test resets state because RuleTester does not call beforeEach.
  _resetState();

  tester.run("prefer-root-relative-imports", rule, {
    valid: [
      {
        // Trivial baseline: the rule is wired up and has no findings yet.
        code: "export const x = 1;",
        filename: resolve(FIXTURES, "basic/src/index.ts"),
      },
    ],
    invalid: [],
  });
});
```

- [ ] **Step 4: Run the rule tests to verify they pass**

Run: `bun test packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`
Expected: 1 test passes — the rule loads, the schema validates, and the empty source has no findings.

- [ ] **Step 5: Run the plugin smoke test**

Run: `bun test --filter @marginallyuseful/soll-eslint-plugin`
Expected: all previous tests still pass, plus the new rule's 1 test.

- [ ] **Step 6: Typecheck and commit**

```bash
bun run --filter @marginallyuseful/soll-eslint-plugin typecheck
bun run format
git add packages/eslint-plugin/src/rules/ packages/eslint-plugin/src/index.ts packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts
git commit -m "feat(eslint-plugin): scaffold prefer-root-relative-imports rule and wire into plugin"
```

---

### Task 4: Implement the rule's happy-path autofix

Make the rule actually do something: walk import declarations, look up edges in the graph, report and autofix mismatches.

**Files:**
- Modify: `packages/eslint-plugin/src/rules/prefer-root-relative-imports.ts`
- Modify: `packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`

- [ ] **Step 1: Add a failing autofix test case**

Modify `packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`. Replace the `tester.run` block with:

```ts
tester.run("prefer-root-relative-imports", rule, {
  valid: [
    {
      code: "export const x = 1;",
      filename: resolve(FIXTURES, "basic/src/index.ts"),
    },
  ],
  invalid: [
    {
      // Sibling import that should be rewritten to workspace-root-relative.
      code: 'import { helper } from "./helper.ts";\nimport { util } from "./util.ts";\nexport const v = helper(util);\n',
      filename: resolve(FIXTURES, "basic/src/index.ts"),
      output:
        'import { helper } from "-/src/helper.ts";\nimport { util } from "-/src/util.ts";\nexport const v = helper(util);\n',
      errors: [
        {
          messageId: "prefer-prefix",
          data: { prefix: "-/", resolved: "src/helper.ts", actual: "./helper.ts" },
        },
        {
          messageId: "prefer-prefix",
          data: { prefix: "-/", resolved: "src/util.ts", actual: "./util.ts" },
        },
      ],
    },
  ],
});
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `bun test packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`
Expected: FAIL — invalid test reports 0 errors but 2 expected.

- [ ] **Step 3: Implement the rule's `create` function**

Replace the rule body in `packages/eslint-plugin/src/rules/prefer-root-relative-imports.ts` (only `create` changes):

```ts
import type { Rule } from "eslint";
import type { Node, Literal } from "estree";
import type { ImportEdge } from "@marginallyuseful/soll-native";
import { getEntryForFile } from "../graph.ts";

type Options = {
  prefix: string;
  unresolved: "skip" | "report";
};

const DEFAULT_OPTIONS: Options = {
  prefix: "-/",
  unresolved: "skip",
};

function readOptions(raw: unknown): Options {
  const parsed = (raw && typeof raw === "object" ? raw : {}) as Partial<Options>;
  return {
    prefix: typeof parsed.prefix === "string" && parsed.prefix.length > 0
      ? parsed.prefix
      : DEFAULT_OPTIONS.prefix,
    unresolved: parsed.unresolved === "report" ? "report" : DEFAULT_OPTIONS.unresolved,
  };
}

const rule: Rule.RuleModule = {
  meta: {
    type: "problem",
    docs: {
      description:
        "Enforce workspace-root-relative imports of the form `<prefix><root-relative-path>`.",
      recommended: true,
    },
    fixable: "code",
    schema: [
      {
        type: "object",
        additionalProperties: false,
        properties: {
          prefix: { type: "string", minLength: 1 },
          unresolved: { type: "string", enum: ["skip", "report"] },
        },
      },
    ],
    messages: {
      "prefer-prefix":
        'Local import should use the workspace-root-relative form ("{{prefix}}{{resolved}}") rather than "{{actual}}".',
      unresolved:
        'soll could not resolve "{{actual}}". The plugin can\'t auto-rewrite to the root-relative form.',
    },
  },

  create(context) {
    const options = readOptions(context.options[0]);
    const filename = context.filename;
    const entry = getEntryForFile(filename);
    if (!entry) return {};

    /**
     * Reports + (when applicable) autofixes a single string literal
     * specifier against the file's `imports[]`.
     */
    function check(literalNode: Literal & { value: string }): void {
      const literal = literalNode.value;
      const edge = entry!.imports.find((e) => e.rawSpecifier === literal);
      if (!edge) return; // external or unclassifiable; out of scope

      if (edge.kind === "unresolved") {
        if (options.unresolved === "report") {
          context.report({
            node: literalNode,
            messageId: "unresolved",
            data: { actual: literal },
          });
        }
        return;
      }

      const expected = options.prefix + edge.to;
      if (literal === expected) return;

      const quote = literalNode.raw && literalNode.raw[0] === "'" ? "'" : '"';
      context.report({
        node: literalNode,
        messageId: "prefer-prefix",
        data: { prefix: options.prefix, resolved: edge.to, actual: literal },
        fix(fixer) {
          return fixer.replaceText(literalNode, `${quote}${expected}${quote}`);
        },
      });
    }

    /**
     * Returns the literal source node when `arg` is a single string-literal
     * argument; `null` when it is anything else (template, identifier,
     * spread, etc.). Used for `import("...")` and `require("...")`.
     */
    function literalArgument(arg: Node | null | undefined): (Literal & { value: string }) | null {
      if (
        arg &&
        arg.type === "Literal" &&
        typeof (arg as Literal).value === "string"
      ) {
        return arg as Literal & { value: string };
      }
      return null;
    }

    return {
      ImportDeclaration(node) {
        const src = node.source as Literal | null;
        if (src && typeof src.value === "string") check(src as Literal & { value: string });
      },
      ExportNamedDeclaration(node) {
        const src = node.source as Literal | null;
        if (src && typeof src.value === "string") check(src as Literal & { value: string });
      },
      ExportAllDeclaration(node) {
        const src = node.source as Literal | null;
        if (src && typeof src.value === "string") check(src as Literal & { value: string });
      },
      ImportExpression(node) {
        const lit = literalArgument(node.source as Node);
        if (lit) check(lit);
      },
      'CallExpression[callee.type="Identifier"][callee.name="require"]'(
        node: { arguments: Node[] },
      ) {
        const lit = literalArgument(node.arguments[0]);
        if (lit) check(lit);
      },
    };
  },
};

export { rule, DEFAULT_OPTIONS, type Options };
export default rule;
```

- [ ] **Step 4: Run the test to verify it passes**

Run: `bun test packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`
Expected: 2 tests pass (1 valid baseline + 1 invalid fix).

- [ ] **Step 5: Typecheck and commit**

```bash
bun run --filter @marginallyuseful/soll-eslint-plugin typecheck
bun run format
git add packages/eslint-plugin/src/rules/prefer-root-relative-imports.ts packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts
git commit -m "feat(eslint-plugin): implement happy-path autofix for prefer-root-relative-imports"
```

---

### Task 5: Cover already-correct, external, and quote-style cases

Add fixtures and test cases for: imports that are already in `-/` form (no fix), imports of external npm packages (silent skip), and single-quoted source preservation.

**Files:**
- Create: `packages/eslint-plugin/__fixtures__/already-correct/.git/HEAD`
- Create: `packages/eslint-plugin/__fixtures__/already-correct/package.json`
- Create: `packages/eslint-plugin/__fixtures__/already-correct/tsconfig.json`
- Create: `packages/eslint-plugin/__fixtures__/already-correct/src/a.ts`
- Create: `packages/eslint-plugin/__fixtures__/already-correct/src/b.ts`
- Create: `packages/eslint-plugin/__fixtures__/external/.git/HEAD`
- Create: `packages/eslint-plugin/__fixtures__/external/package.json`
- Create: `packages/eslint-plugin/__fixtures__/external/tsconfig.json`
- Create: `packages/eslint-plugin/__fixtures__/external/node_modules/some-pkg/package.json`
- Create: `packages/eslint-plugin/__fixtures__/external/node_modules/some-pkg/index.js`
- Create: `packages/eslint-plugin/__fixtures__/external/src/main.ts`
- Modify: `packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`

- [ ] **Step 1: Create the `already-correct` fixture**

`packages/eslint-plugin/__fixtures__/already-correct/.git/HEAD`:

```
ref: refs/heads/main
```

`packages/eslint-plugin/__fixtures__/already-correct/package.json`:

```json
{ "name": "already-correct-fixture", "private": true, "version": "0.0.0" }
```

`packages/eslint-plugin/__fixtures__/already-correct/tsconfig.json`:

```json
{
  "compilerOptions": {
    "moduleResolution": "bundler",
    "allowImportingTsExtensions": true,
    "paths": { "-/*": ["./*"] }
  }
}
```

`packages/eslint-plugin/__fixtures__/already-correct/src/a.ts`:

```ts
import { b } from "-/src/b.ts";
export const a = b + 1;
```

`packages/eslint-plugin/__fixtures__/already-correct/src/b.ts`:

```ts
export const b = 1;
```

- [ ] **Step 2: Create the `external` fixture**

`packages/eslint-plugin/__fixtures__/external/.git/HEAD`:

```
ref: refs/heads/main
```

`packages/eslint-plugin/__fixtures__/external/package.json`:

```json
{ "name": "external-fixture", "private": true, "version": "0.0.0", "dependencies": { "some-pkg": "*" } }
```

`packages/eslint-plugin/__fixtures__/external/tsconfig.json`:

```json
{
  "compilerOptions": {
    "moduleResolution": "bundler",
    "allowImportingTsExtensions": true,
    "paths": { "-/*": ["./*"] }
  }
}
```

`packages/eslint-plugin/__fixtures__/external/node_modules/some-pkg/package.json`:

```json
{ "name": "some-pkg", "version": "1.0.0", "main": "index.js" }
```

`packages/eslint-plugin/__fixtures__/external/node_modules/some-pkg/index.js`:

```js
module.exports = {};
```

`packages/eslint-plugin/__fixtures__/external/src/main.ts`:

```ts
import pkg from "some-pkg";
export const x = pkg;
```

- [ ] **Step 3: Add the test cases**

Append to the `valid` array in `packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`:

```ts
    {
      // Already-correct: literal already equals "-/<edge.to>" — no report, no fix.
      code: 'import { b } from "-/src/b.ts";\nexport const a = b + 1;\n',
      filename: resolve(FIXTURES, "already-correct/src/a.ts"),
    },
    {
      // External package — soll places it in `externalImports[]`, not `imports[]`.
      // The literal has no matching file→file edge; the rule silently passes.
      code: 'import pkg from "some-pkg";\nexport const x = pkg;\n',
      filename: resolve(FIXTURES, "external/src/main.ts"),
    },
```

And add one more `invalid` case for single-quote preservation:

```ts
    {
      // Single-quote source — autofix preserves the quote style.
      code: "import { helper } from './helper.ts';\nexport const v = helper;\n",
      filename: resolve(FIXTURES, "basic/src/index.ts"),
      output: "import { helper } from '-/src/helper.ts';\nexport const v = helper;\n",
      errors: [
        {
          messageId: "prefer-prefix",
          data: { prefix: "-/", resolved: "src/helper.ts", actual: "./helper.ts" },
        },
      ],
    },
```

- [ ] **Step 4: Run the tests**

Run: `bun test packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`
Expected: all valid + invalid cases pass.

- [ ] **Step 5: Commit**

```bash
bun run format
git add packages/eslint-plugin/__fixtures__/already-correct/ packages/eslint-plugin/__fixtures__/external/ packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts
git commit -m "test(eslint-plugin): cover already-correct, external, and quote-style cases"
```

---

### Task 6: Cover unresolved imports under both `unresolved` modes

Add a fixture with a missing target, and test both `unresolved: "skip"` (default — silent pass) and `unresolved: "report"` (report, no autofix).

**Files:**
- Create: `packages/eslint-plugin/__fixtures__/unresolved/.git/HEAD`
- Create: `packages/eslint-plugin/__fixtures__/unresolved/package.json`
- Create: `packages/eslint-plugin/__fixtures__/unresolved/tsconfig.json`
- Create: `packages/eslint-plugin/__fixtures__/unresolved/src/main.ts`
- Modify: `packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`

- [ ] **Step 1: Create the `unresolved` fixture**

`packages/eslint-plugin/__fixtures__/unresolved/.git/HEAD`:

```
ref: refs/heads/main
```

`packages/eslint-plugin/__fixtures__/unresolved/package.json`:

```json
{ "name": "unresolved-fixture", "private": true, "version": "0.0.0" }
```

`packages/eslint-plugin/__fixtures__/unresolved/tsconfig.json`:

```json
{
  "compilerOptions": {
    "moduleResolution": "bundler",
    "allowImportingTsExtensions": true,
    "paths": { "-/*": ["./*"] }
  }
}
```

`packages/eslint-plugin/__fixtures__/unresolved/src/main.ts`:

```ts
// Intentionally points at a non-existent module so soll classifies it as unresolved.
import { thing } from "./does-not-exist.ts";
export const x = thing;
```

- [ ] **Step 2: Add the test cases**

Append to `valid`:

```ts
    {
      // Default `unresolved: "skip"` — soll cannot resolve, rule passes silently.
      code: 'import { thing } from "./does-not-exist.ts";\nexport const x = thing;\n',
      filename: resolve(FIXTURES, "unresolved/src/main.ts"),
    },
```

Append to `invalid`:

```ts
    {
      // Opt-in `unresolved: "report"` — rule reports, no autofix.
      code: 'import { thing } from "./does-not-exist.ts";\nexport const x = thing;\n',
      filename: resolve(FIXTURES, "unresolved/src/main.ts"),
      options: [{ unresolved: "report" }],
      // No `output` — RuleTester treats absence as "no fix expected".
      errors: [
        {
          messageId: "unresolved",
          data: { actual: "./does-not-exist.ts" },
        },
      ],
    },
```

- [ ] **Step 3: Run the tests**

Run: `bun test packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`
Expected: all tests pass.

- [ ] **Step 4: Commit**

```bash
bun run format
git add packages/eslint-plugin/__fixtures__/unresolved/ packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts
git commit -m "test(eslint-plugin): cover unresolved imports under skip/report modes"
```

---

### Task 7: Cover dynamic `import()`, CommonJS `require()`, and re-exports

Add fixtures and tests for the remaining triggering AST sites: dynamic import (literal + non-literal), `require()` in `.cjs`, and `export … from`.

**Files:**
- Create: `packages/eslint-plugin/__fixtures__/dynamic/.git/HEAD`
- Create: `packages/eslint-plugin/__fixtures__/dynamic/package.json`
- Create: `packages/eslint-plugin/__fixtures__/dynamic/tsconfig.json`
- Create: `packages/eslint-plugin/__fixtures__/dynamic/src/main.ts`
- Create: `packages/eslint-plugin/__fixtures__/dynamic/src/helper.ts`
- Create: `packages/eslint-plugin/__fixtures__/cjs/.git/HEAD`
- Create: `packages/eslint-plugin/__fixtures__/cjs/package.json`
- Create: `packages/eslint-plugin/__fixtures__/cjs/tsconfig.json`
- Create: `packages/eslint-plugin/__fixtures__/cjs/src/main.cjs`
- Create: `packages/eslint-plugin/__fixtures__/cjs/src/helper.cjs`
- Modify: `packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`

- [ ] **Step 1: Create the `dynamic` fixture**

`packages/eslint-plugin/__fixtures__/dynamic/.git/HEAD`:

```
ref: refs/heads/main
```

`packages/eslint-plugin/__fixtures__/dynamic/package.json`:

```json
{ "name": "dynamic-fixture", "private": true, "version": "0.0.0" }
```

`packages/eslint-plugin/__fixtures__/dynamic/tsconfig.json`:

```json
{
  "compilerOptions": {
    "moduleResolution": "bundler",
    "allowImportingTsExtensions": true,
    "paths": { "-/*": ["./*"] }
  }
}
```

`packages/eslint-plugin/__fixtures__/dynamic/src/main.ts`:

```ts
export async function load(name: string): Promise<unknown> {
  const a = await import("./helper.ts");
  const b = await import(name);
  return [a, b];
}
```

`packages/eslint-plugin/__fixtures__/dynamic/src/helper.ts`:

```ts
export const helper = 1;
```

- [ ] **Step 2: Create the `cjs` fixture**

`packages/eslint-plugin/__fixtures__/cjs/.git/HEAD`:

```
ref: refs/heads/main
```

`packages/eslint-plugin/__fixtures__/cjs/package.json`:

```json
{ "name": "cjs-fixture", "private": true, "version": "0.0.0" }
```

`packages/eslint-plugin/__fixtures__/cjs/tsconfig.json`:

```json
{
  "compilerOptions": {
    "moduleResolution": "node",
    "paths": { "-/*": ["./*"] }
  }
}
```

`packages/eslint-plugin/__fixtures__/cjs/src/main.cjs`:

```js
const { helper } = require("./helper.cjs");
module.exports = { value: helper };
```

`packages/eslint-plugin/__fixtures__/cjs/src/helper.cjs`:

```js
exports.helper = 1;
```

- [ ] **Step 3: Add the test cases**

Append to `invalid` in the test file:

```ts
    {
      // Dynamic import with literal arg → autofix; dynamic import with identifier → skipped.
      code:
        "export async function load(name) {\n" +
        '  const a = await import("./helper.ts");\n' +
        "  const b = await import(name);\n" +
        "  return [a, b];\n" +
        "}\n",
      filename: resolve(FIXTURES, "dynamic/src/main.ts"),
      output:
        "export async function load(name) {\n" +
        '  const a = await import("-/src/helper.ts");\n' +
        "  const b = await import(name);\n" +
        "  return [a, b];\n" +
        "}\n",
      errors: [
        {
          messageId: "prefer-prefix",
          data: { prefix: "-/", resolved: "src/helper.ts", actual: "./helper.ts" },
        },
      ],
    },
    {
      // CJS require with literal arg.
      code:
        'const { helper } = require("./helper.cjs");\n' +
        "module.exports = { value: helper };\n",
      filename: resolve(FIXTURES, "cjs/src/main.cjs"),
      output:
        'const { helper } = require("-/src/helper.cjs");\n' +
        "module.exports = { value: helper };\n",
      languageOptions: { sourceType: "commonjs" },
      errors: [
        {
          messageId: "prefer-prefix",
          data: { prefix: "-/", resolved: "src/helper.cjs", actual: "./helper.cjs" },
        },
      ],
    },
    {
      // `export … from` re-export.
      code: 'export { helper } from "./helper.ts";\n',
      filename: resolve(FIXTURES, "basic/src/index.ts"),
      output: 'export { helper } from "-/src/helper.ts";\n',
      errors: [
        {
          messageId: "prefer-prefix",
          data: { prefix: "-/", resolved: "src/helper.ts", actual: "./helper.ts" },
        },
      ],
    },
    {
      // `export *` re-export.
      code: 'export * from "./util.ts";\n',
      filename: resolve(FIXTURES, "basic/src/index.ts"),
      output: 'export * from "-/src/util.ts";\n',
      errors: [
        {
          messageId: "prefer-prefix",
          data: { prefix: "-/", resolved: "src/util.ts", actual: "./util.ts" },
        },
      ],
    },
```

- [ ] **Step 4: Run the tests**

Run: `bun test packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`
Expected: all cases pass.

- [ ] **Step 5: Commit**

```bash
bun run format
git add packages/eslint-plugin/__fixtures__/dynamic/ packages/eslint-plugin/__fixtures__/cjs/ packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts
git commit -m "test(eslint-plugin): cover dynamic import, CJS require, and re-exports"
```

---

### Task 8: Cover custom prefix and workspace-package-name imports

Add a test case using a non-default prefix (`~/`) and a fixture exercising a workspace package imported by its npm name.

**Files:**
- Create: `packages/eslint-plugin/__fixtures__/workspace-package-name/.git/HEAD`
- Create: `packages/eslint-plugin/__fixtures__/workspace-package-name/package.json`
- Create: `packages/eslint-plugin/__fixtures__/workspace-package-name/tsconfig.json`
- Create: `packages/eslint-plugin/__fixtures__/workspace-package-name/packages/sibling/package.json`
- Create: `packages/eslint-plugin/__fixtures__/workspace-package-name/packages/sibling/src/index.ts`
- Create: `packages/eslint-plugin/__fixtures__/workspace-package-name/packages/main/package.json`
- Create: `packages/eslint-plugin/__fixtures__/workspace-package-name/packages/main/src/index.ts`
- Modify: `packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`

- [ ] **Step 1: Create the workspace-package-name fixture**

`packages/eslint-plugin/__fixtures__/workspace-package-name/.git/HEAD`:

```
ref: refs/heads/main
```

`packages/eslint-plugin/__fixtures__/workspace-package-name/package.json`:

```json
{
  "name": "workspace-pkg-fixture",
  "private": true,
  "version": "0.0.0",
  "workspaces": ["packages/*"]
}
```

`packages/eslint-plugin/__fixtures__/workspace-package-name/tsconfig.json`:

```json
{
  "compilerOptions": {
    "moduleResolution": "bundler",
    "allowImportingTsExtensions": true,
    "paths": { "-/*": ["./*"] }
  }
}
```

`packages/eslint-plugin/__fixtures__/workspace-package-name/packages/sibling/package.json`:

```json
{ "name": "@scope/sibling", "version": "0.0.0", "main": "src/index.ts" }
```

`packages/eslint-plugin/__fixtures__/workspace-package-name/packages/sibling/src/index.ts`:

```ts
export const sibling = 42;
```

`packages/eslint-plugin/__fixtures__/workspace-package-name/packages/main/package.json`:

```json
{ "name": "@scope/main", "version": "0.0.0", "dependencies": { "@scope/sibling": "*" } }
```

`packages/eslint-plugin/__fixtures__/workspace-package-name/packages/main/src/index.ts`:

```ts
import { sibling } from "@scope/sibling";
export const main = sibling;
```

- [ ] **Step 2: Add the test cases**

Append to `invalid`:

```ts
    {
      // Custom prefix: same shape as the basic happy path but the rule option
      // overrides the default "-/" with "~/".
      code: 'import { helper } from "./helper.ts";\nexport const v = helper;\n',
      filename: resolve(FIXTURES, "basic/src/index.ts"),
      options: [{ prefix: "~/" }],
      output: 'import { helper } from "~/src/helper.ts";\nexport const v = helper;\n',
      errors: [
        {
          messageId: "prefer-prefix",
          data: { prefix: "~/", resolved: "src/helper.ts", actual: "./helper.ts" },
        },
      ],
    },
    {
      // Workspace package referenced by its npm name. Soll's resolver follows
      // the package.json `main` field into the sibling source. The rule
      // rewrites to the prefix form.
      code: 'import { sibling } from "@scope/sibling";\nexport const main = sibling;\n',
      filename: resolve(FIXTURES, "workspace-package-name/packages/main/src/index.ts"),
      output:
        'import { sibling } from "-/packages/sibling/src/index.ts";\nexport const main = sibling;\n',
      errors: [
        {
          messageId: "prefer-prefix",
          data: {
            prefix: "-/",
            resolved: "packages/sibling/src/index.ts",
            actual: "@scope/sibling",
          },
        },
      ],
    },
```

- [ ] **Step 3: Run the tests**

Run: `bun test packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts`
Expected: all cases pass.

If the workspace-package-name case fails because soll's resolver treats `@scope/sibling` differently than expected (e.g. as external), inspect the actual `entry.imports` produced for the fixture file. The fixture's soll config defaults likely need `resolve.workspaces = true`. If so, add a `soll.toml` to the fixture root with `[resolve]\nworkspaces = true\n` and re-run.

- [ ] **Step 4: Commit**

```bash
bun run format
git add packages/eslint-plugin/__fixtures__/workspace-package-name/ packages/eslint-plugin/src/__tests__/prefer-root-relative-imports.test.ts
git commit -m "test(eslint-plugin): cover custom prefix and workspace-package-name rewrite"
```

---

### Task 9: Layer 2 — programmatic ESLint smoke test

Verify the plugin loads cleanly through ESLint's public API and produces the same fixes as the unit tests.

**Files:**
- Create: `packages/eslint-plugin/src/__tests__/smoke.test.ts`

- [ ] **Step 1: Write the failing smoke test**

Write `packages/eslint-plugin/src/__tests__/smoke.test.ts`:

```ts
import { describe, test, expect } from "bun:test";
import { ESLint } from "eslint";
import { resolve, dirname } from "node:path";
import { readFileSync } from "node:fs";
import plugin from "../index.ts";
import { _resetState } from "../graph.ts";

const FIXTURES = resolve(import.meta.dirname, "../../__fixtures__");

describe("plugin smoke (programmatic ESLint)", () => {
  test("loads the plugin and reports a fixable violation on a basic-fixture file", async () => {
    _resetState();

    const eslint = new ESLint({
      cwd: resolve(FIXTURES, "basic"),
      overrideConfigFile: true,
      overrideConfig: [
        {
          plugins: { soll: plugin as never },
          rules: { "soll/prefer-root-relative-imports": "error" },
        },
      ],
      fix: false,
    });

    const file = resolve(FIXTURES, "basic/src/index.ts");
    const results = await eslint.lintText(readFileSync(file, "utf8"), { filePath: file });

    expect(results).toHaveLength(1);
    const messages = results[0]!.messages;
    // Two `./*.ts` imports in basic/src/index.ts → two reports.
    expect(messages).toHaveLength(2);
    expect(messages.every((m) => m.ruleId === "soll/prefer-root-relative-imports")).toBe(true);
    expect(messages.every((m) => m.fix !== undefined)).toBe(true);
  });
});
```

- [ ] **Step 2: Run the smoke test**

Run: `bun test packages/eslint-plugin/src/__tests__/smoke.test.ts`
Expected: 1 test passes — confirms `new ESLint(...)` can load the plugin synthetically and the rule fires.

- [ ] **Step 3: Run the full plugin test suite**

Run: `bun test --filter @marginallyuseful/soll-eslint-plugin`
Expected: all tests pass (graph, rule, smoke, plugin shape).

- [ ] **Step 4: Commit**

```bash
bun run format
git add packages/eslint-plugin/src/__tests__/smoke.test.ts
git commit -m "test(eslint-plugin): programmatic ESLint smoke test"
```

---

### Task 10: Dogfood — root-level lint script and autofix repo violations

Add a workspace-root flat config that turns the rule on across the repo, run autofix, and commit the result. This is the spec's Layer 3.

**Files:**
- Create: `eslint.config.mjs` (workspace root)
- Modify: root `package.json`
- Various: any source files autofixed by the rule

- [ ] **Step 1: Add a workspace-root eslint flat config at `eslint.config.mjs`**

```js
import sollPlugin from "@marginallyuseful/soll-eslint-plugin";
import tsParser from "@typescript-eslint/parser";

export default [
  {
    ignores: [
      "**/dist/**",
      "**/node_modules/**",
      "**/.next/**",
      "**/target/**",
      "**/.git/**",
      "packages/eslint-plugin/__fixtures__/**",
      "spikes/**",
      "sites/landing/**",
      "**/build/**",
    ],
  },
  {
    files: ["**/*.{ts,tsx,mts,cts}"],
    languageOptions: {
      parser: tsParser,
      ecmaVersion: "latest",
      sourceType: "module",
    },
    plugins: { soll: sollPlugin },
    rules: { "soll/prefer-root-relative-imports": "error" },
  },
  {
    files: ["**/*.{js,mjs,cjs,jsx}"],
    languageOptions: {
      ecmaVersion: "latest",
      sourceType: "module",
    },
    plugins: { soll: sollPlugin },
    rules: { "soll/prefer-root-relative-imports": "error" },
  },
];
```

- [ ] **Step 2: Add lint scripts to the root `package.json`**

Modify the `scripts` block, adding two entries (and preserving the existing entries):

```json
"lint": "eslint .",
"lint:fix": "eslint . --fix",
```

Add `eslint`, `@typescript-eslint/parser`, and `@marginallyuseful/soll-eslint-plugin` to the root `devDependencies`:

```json
"@marginallyuseful/soll-eslint-plugin": "workspace:*",
"@typescript-eslint/parser": "^8.0.0",
"eslint": "^9.0.0",
```

- [ ] **Step 3: Install the new root deps**

Run: `bun install`
Expected: bun resolves the new workspace dep. Lockfile updates.

- [ ] **Step 4: Run lint to find violations**

Run: `bun run lint 2>&1 | tee /tmp/eslint-baseline.log | tail -40`
Expected: a list of violations including (at least) the relative-import sites surveyed during brainstorming:
- `packages/playwright/src/fixture.ts`
- `packages/turbopack/src/scanner.ts`
- `packages/turbopack/src/index.ts`
- The `../../../../crates/napi/...` test-file imports under `packages/{vite,webpack,turbopack}/src/__tests__/`

If lint exits with a non-zero status due to module resolution or parser errors before reaching the rule, fix the eslint config (e.g. tighten `files` globs or add to `ignores`) before proceeding.

- [ ] **Step 5: Run autofix**

Run: `bun run lint:fix`
Expected: most violations auto-rewritten in place. Re-run `bun run lint` to confirm zero remaining errors. Any leftovers are unresolved (default `unresolved: "skip"` so this should be empty) or non-autofixable edge cases.

- [ ] **Step 6: Verify nothing broke**

Run the workspace's existing checks:

```bash
bun run format
bun run --filter '*' typecheck
bun run --filter '*' test
```

If any tests or typechecks fail because an autofix to `-/` broke runtime resolution (e.g. bun:test couldn't resolve a `-/` alias for a sibling), one of:

a) Add a targeted `mock.module(...)` bridge in the test file (see `packages/turbopack/src/__tests__/scanner.test.ts:5` for the existing pattern), then re-run.
b) Adjust the eslint config's `files`/`ignores` to skip the file for now and revisit.
c) Revert the specific autofix and add a per-file lint-disable comment with a short rationale.

- [ ] **Step 7: Commit the dogfood pass**

```bash
git add eslint.config.mjs package.json bun.lock
git commit -m "feat(eslint-plugin): add workspace lint config and lint scripts"

git add -u  # all autofixed source files
git commit -m "chore: autofix imports to workspace-root-relative form"
```

Two separate commits keep the config addition reviewable apart from the file rewrites.

- [ ] **Step 8: Final verification sweep**

Run: `bun run lint && bun run --filter '*' test && bun run --filter '*' typecheck`
Expected: all green. The plugin is now self-enforcing on its source repo.

---

## Self-review

**1. Spec coverage:**
- Package layout & public surface → Task 1.
- Rule semantics (triggering AST sites, decision table, quote-style preservation, no-infinite-fix-loop) → Task 4 (logic) + Tasks 5–8 (full coverage).
- Workspace-package-name handling → Task 8.
- Diagnostics (both messageIds) → Task 4 (`prefer-prefix`) + Task 6 (`unresolved`).
- Rule options → Task 4 (schema) + Tasks 6, 8 (option-driven cases).
- Graph access (module-scoped state, per-visit `getGraph`, multi-root key) → Task 2.
- Error handling table → Covered implicitly by the rule's defensive null-checks (Task 4) and graph helper's try/catch around `getGitRoot` (Task 2).
- Layer 1 RuleTester fixtures → Tasks 5–8 cover every fixture from the spec's Layer 1 table.
- Layer 2 programmatic ESLint smoke test → Task 9.
- Layer 3 dogfood on the soll repo → Task 10.

**2. Placeholder scan:** No "TBD" / "TODO" / "fill in details" / "similar to Task N" in any task. Each task contains the exact code to write.

**3. Type consistency:**
- `getEntryForFile(absPath: string) → FileEntry | null` is referenced consistently in graph.ts (Task 2) and in the rule (Task 4).
- `_resetState()` is exported from graph.ts (Task 2) and called from both rule tests (Task 3+) and smoke test (Task 9).
- Option keys (`prefix`, `unresolved`) and values (`"skip"` / `"report"`) match between schema (Task 4), `readOptions` (Task 4), and tests (Tasks 6, 8).
- MessageIds (`prefer-prefix`, `unresolved`) match between rule meta (Task 3 / Task 4) and tests (Tasks 4, 6).

**4. Plan-time deviation flagged:** The `include: [currentRel]` refinement (vs spec's `include: []`) is called out in the "Plan-time refinements vs spec" section above and used consistently in Task 2.
