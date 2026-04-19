# Dual-Format Packages Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Move soll-jest, soll-vitest, and soll-bun to dual-format (ESM + CJS) builds with conditional exports maps.

**Architecture:** Each package gets `"type": "module"` and conditional exports. The existing oxc-transform pipeline produces ESM output; a new esbuild `transformSync` step converts ESM to CJS. A shared helper in build-tools keeps the CJS transform DRY across all three build scripts.

**Tech Stack:** oxc-transform (ESM + declarations), esbuild (CJS conversion), Node.js build scripts

---

### Task 1: Add CJS transform helper to build-tools

**Files:**
- Modify: `packages/build-tools/package.json`
- Modify: `packages/build-tools/index.mjs`

- [ ] **Step 1: Add esbuild dependency**

In `packages/build-tools/package.json`, add `esbuild` as a dependency (not devDependency — consumers of build-tools need it at build time):

```json
{
  "name": "@marginallyuseful/soll-build-tools",
  "version": "0.1.0",
  "private": true,
  "description": "Shared build utilities for soll workspace packages — rewrites -/ import paths",
  "type": "module",
  "main": "index.mjs",
  "exports": {
    ".": "./index.mjs"
  },
  "dependencies": {
    "esbuild": "^0.25.0"
  },
  "license": "MIT"
}
```

- [ ] **Step 2: Install the dependency**

Run: `bun install`

- [ ] **Step 3: Add `transformToCjs` helper to `index.mjs`**

Append this function to `packages/build-tools/index.mjs` after the existing `rewriteImportPaths` function:

```js
import { transformSync as esbuildTransformSync } from "esbuild";

/**
 * Converts ESM JavaScript source code to CommonJS format.
 *
 * Uses esbuild's transformSync to convert `import`/`export` statements
 * to `require`/`module.exports`. Handles `import.meta.url` → `__filename`
 * conversion automatically.
 *
 * @param {string} esmCode  ESM JavaScript source code (already type-stripped).
 * @param {string} filename Source filename for error messages (e.g. `"index.js"`).
 * @returns {string} CJS JavaScript source code.
 */
export function transformToCjs(esmCode, filename) {
  const result = esbuildTransformSync(esmCode, {
    format: "cjs",
    platform: "node",
    sourcefile: filename,
  });
  return result.code;
}
```

- [ ] **Step 4: Verify the helper works**

Run: `node -e "import { transformToCjs } from '@marginallyuseful/soll-build-tools'; console.log(transformToCjs('export const x = 1;', 'test.js'));"` from the repo root.

Expected: Output contains `module.exports` or `exports.x` — CJS format.

- [ ] **Step 5: Commit**

```bash
git add packages/build-tools/package.json packages/build-tools/index.mjs bun.lock
git commit -m "feat(build-tools): add transformToCjs helper for dual-format builds"
```

---

### Task 2: Update soll-vitest to dual-format

Simplest package (2 entry points, no special cases). Establishes the pattern for the others.

**Files:**
- Modify: `packages/vitest/package.json`
- Modify: `packages/vitest/build.mjs`

- [ ] **Step 1: Update `package.json` exports and type**

Replace the full contents of `packages/vitest/package.json` with:

```json
{
  "name": "@marginallyuseful/soll-vitest",
  "version": "0.1.0",
  "description": "Vitest integration for soll — scopes test runs to affected files",
  "type": "module",
  "main": "./dist/index.cjs",
  "module": "./dist/index.js",
  "types": "./dist/index.d.ts",
  "exports": {
    ".": {
      "import": { "types": "./dist/index.d.ts", "default": "./dist/index.js" },
      "require": { "types": "./dist/index.d.cts", "default": "./dist/index.cjs" }
    },
    "./sequencer": {
      "import": { "types": "./dist/sequencer.d.ts", "default": "./dist/sequencer.js" },
      "require": { "types": "./dist/sequencer.d.cts", "default": "./dist/sequencer.cjs" }
    }
  },
  "files": [
    "dist"
  ],
  "scripts": {
    "build": "node build.mjs",
    "test": "vitest run",
    "test:oss": "SOLL_OSS=1 vitest run --testTimeout 180000 --config vitest.oss.config.ts",
    "typecheck": "tsc --noEmit"
  },
  "dependencies": {
    "@marginallyuseful/soll-native": "workspace:*"
  },
  "devDependencies": {
    "@marginallyuseful/soll-build-tools": "workspace:*",
    "oxc-transform": "^0.126.0",
    "typescript": "^5.0.0",
    "vitest": "^3.0.0"
  },
  "peerDependencies": {
    "vitest": "^3.0.0"
  },
  "license": "MIT"
}
```

- [ ] **Step 2: Update `build.mjs` to produce dual-format output**

Replace the full contents of `packages/vitest/build.mjs` with:

```js
#!/usr/bin/env node
/**
 * Build script for @soll/vitest.
 *
 * Rewrites `-/` root-relative imports to workspace package names,
 * then produces dual-format output:
 * - ESM (.js) + sourcemap (.js.map) via oxc-transform
 * - CJS (.cjs) via esbuild transform
 * - Declarations (.d.ts + .d.cts) via oxc-transform isolatedDeclarations
 */

import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join } from "node:path";
import { transformSync } from "oxc-transform";
import { getWorkspacePackages, rewriteImportPaths, transformToCjs } from "@marginallyuseful/soll-build-tools";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const distDir = resolve(__dirname, "dist");

const SOURCE_FILES = [
  "src/index.ts",
  "src/sequencer.ts",
];

const workspacePackages = getWorkspacePackages(repoRoot);

if (!existsSync(distDir)) {
  mkdirSync(distDir, { recursive: true });
}

for (const file of SOURCE_FILES) {
  const absPath = resolve(__dirname, file);
  const source = readFileSync(absPath, "utf8");

  const rootRelPath = "packages/vitest/" + file;
  const rewritten = rewriteImportPaths(source, rootRelPath, repoRoot, workspacePackages);

  // ESM output + declarations via oxc-transform
  const result = transformSync(absPath, rewritten, {
    sourcemap: true,
    typescript: { declaration: true },
  });

  const stem = basename(file).replace(/\.ts$/, "");
  writeFileSync(join(distDir, stem + ".js"), result.code);
  if (result.map) {
    writeFileSync(join(distDir, stem + ".js.map"), JSON.stringify(result.map));
  }
  if (result.declaration) {
    writeFileSync(join(distDir, stem + ".d.ts"), result.declaration);
    writeFileSync(join(distDir, stem + ".d.cts"), result.declaration);
  }

  // CJS output via esbuild
  const cjsCode = transformToCjs(result.code, stem + ".js");
  writeFileSync(join(distDir, stem + ".cjs"), cjsCode);
}

console.log("==> Build complete.");
```

- [ ] **Step 3: Build and verify output**

Run: `cd packages/vitest && node build.mjs`

Then verify the output files exist and have the right format:

```bash
# Check files exist
ls packages/vitest/dist/

# Expected: index.cjs  index.d.cts  index.d.ts  index.js  index.js.map  sequencer.cjs  sequencer.d.cts  sequencer.d.ts  sequencer.js  sequencer.js.map
```

```bash
# ESM output should have import/export
head -3 packages/vitest/dist/index.js
# Expected: contains `import` or `export`

# CJS output should have require/exports
head -3 packages/vitest/dist/index.cjs
# Expected: contains `require` or `module.exports` or `exports.`
```

- [ ] **Step 4: Commit**

```bash
git add packages/vitest/package.json packages/vitest/build.mjs
git commit -m "feat(vitest): dual-format build with conditional exports map"
```

---

### Task 3: Update soll-bun to dual-format

Same pattern as vitest. 2 entry points: `.` and `./preload`.

**Files:**
- Modify: `packages/bun/package.json`
- Modify: `packages/bun/build.mjs`

- [ ] **Step 1: Update `package.json` exports and type**

Replace the full contents of `packages/bun/package.json` with:

```json
{
  "name": "@marginallyuseful/soll-bun",
  "version": "0.1.0",
  "description": "Bun test integration for soll — scopes test runs to affected files",
  "type": "module",
  "main": "./dist/index.cjs",
  "module": "./dist/index.js",
  "types": "./dist/index.d.ts",
  "exports": {
    ".": {
      "import": { "types": "./dist/index.d.ts", "default": "./dist/index.js" },
      "require": { "types": "./dist/index.d.cts", "default": "./dist/index.cjs" }
    },
    "./preload": {
      "import": { "types": "./dist/preload.d.ts", "default": "./dist/preload.js" },
      "require": { "types": "./dist/preload.d.cts", "default": "./dist/preload.cjs" }
    }
  },
  "files": [
    "dist"
  ],
  "scripts": {
    "build": "node build.mjs",
    "typecheck": "tsc --noEmit"
  },
  "dependencies": {
    "@marginallyuseful/soll-native": "workspace:*"
  },
  "devDependencies": {
    "@marginallyuseful/soll-build-tools": "workspace:*",
    "oxc-transform": "^0.126.0",
    "typescript": "^5.0.0"
  },
  "peerDependencies": {
    "bun-types": ">=1.0.0"
  },
  "license": "MIT"
}
```

- [ ] **Step 2: Update `build.mjs` to produce dual-format output**

Replace the full contents of `packages/bun/build.mjs` with:

```js
#!/usr/bin/env node
/**
 * Build script for @soll/bun.
 *
 * Rewrites `-/` root-relative imports to workspace package names,
 * then produces dual-format output:
 * - ESM (.js) + sourcemap (.js.map) via oxc-transform
 * - CJS (.cjs) via esbuild transform
 * - Declarations (.d.ts + .d.cts) via oxc-transform isolatedDeclarations
 */

import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join } from "node:path";
import { transformSync } from "oxc-transform";
import { getWorkspacePackages, rewriteImportPaths, transformToCjs } from "@marginallyuseful/soll-build-tools";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const distDir = resolve(__dirname, "dist");

const SOURCE_FILES = [
  "src/index.ts",
  "src/preload.ts",
];

const workspacePackages = getWorkspacePackages(repoRoot);

if (!existsSync(distDir)) {
  mkdirSync(distDir, { recursive: true });
}

for (const file of SOURCE_FILES) {
  const absPath = resolve(__dirname, file);
  const source = readFileSync(absPath, "utf8");

  const rootRelPath = "packages/bun/" + file;
  const rewritten = rewriteImportPaths(source, rootRelPath, repoRoot, workspacePackages);

  // ESM output + declarations via oxc-transform
  const result = transformSync(absPath, rewritten, {
    sourcemap: true,
    typescript: { declaration: true },
  });

  const stem = basename(file).replace(/\.ts$/, "");
  writeFileSync(join(distDir, stem + ".js"), result.code);
  if (result.map) {
    writeFileSync(join(distDir, stem + ".js.map"), JSON.stringify(result.map));
  }
  if (result.declaration) {
    writeFileSync(join(distDir, stem + ".d.ts"), result.declaration);
    writeFileSync(join(distDir, stem + ".d.cts"), result.declaration);
  }

  // CJS output via esbuild
  const cjsCode = transformToCjs(result.code, stem + ".js");
  writeFileSync(join(distDir, stem + ".cjs"), cjsCode);
}

console.log("==> Build complete.");
```

- [ ] **Step 3: Build and verify output**

Run: `cd packages/bun && node build.mjs`

Then verify:

```bash
ls packages/bun/dist/
# Expected: index.cjs  index.d.cts  index.d.ts  index.js  index.js.map  preload.cjs  preload.d.cts  preload.d.ts  preload.js  preload.js.map
```

- [ ] **Step 4: Commit**

```bash
git add packages/bun/package.json packages/bun/build.mjs
git commit -m "feat(bun): dual-format build with conditional exports map"
```

---

### Task 4: Update soll-jest to dual-format

Most complex package: 4 entry points, jest-preset ESM conversion, root-level shim file.

**Files:**
- Modify: `packages/jest/src/jest-preset.ts`
- Modify: `packages/jest/jest-preset.js`
- Modify: `packages/jest/package.json`
- Modify: `packages/jest/build.mjs`

- [ ] **Step 1: Convert `jest-preset.ts` to ESM**

Replace the full contents of `packages/jest/src/jest-preset.ts` with:

```ts
/**
 * Jest preset configuration for @soll/jest.
 *
 * When a user sets `"preset": "@soll/jest"` in their Jest config,
 * this preset automatically configures the test sequencer and watch plugin
 * so that only tests affected by git changes are run.
 */

import { createRequire } from "node:module";

const require = createRequire(import.meta.url);

export default {
  testSequencer: require.resolve("./sequencer.js"),
  watchPlugins: [require.resolve("./watch-plugin.js")],
};
```

- [ ] **Step 2: Convert root `jest-preset.js` shim to ESM**

Replace the full contents of `packages/jest/jest-preset.js` with:

```js
// Root-level preset entry point — Jest resolves presets by looking for
// jest-preset.js at the package root. Delegates to the compiled source.
export { default } from "./dist/jest-preset.js";
```

- [ ] **Step 3: Update `package.json` exports and type**

Replace the full contents of `packages/jest/package.json` with:

```json
{
  "name": "@marginallyuseful/soll-jest",
  "version": "0.1.0",
  "description": "Jest integration for soll — scope test runs to affected files",
  "type": "module",
  "main": "./dist/index.cjs",
  "module": "./dist/index.js",
  "types": "./dist/index.d.ts",
  "exports": {
    ".": {
      "import": { "types": "./dist/index.d.ts", "default": "./dist/index.js" },
      "require": { "types": "./dist/index.d.cts", "default": "./dist/index.cjs" }
    },
    "./jest-preset": {
      "import": { "types": "./dist/jest-preset.d.ts", "default": "./dist/jest-preset.js" },
      "require": { "types": "./dist/jest-preset.d.cts", "default": "./dist/jest-preset.cjs" }
    },
    "./sequencer": {
      "import": { "types": "./dist/sequencer.d.ts", "default": "./dist/sequencer.js" },
      "require": { "types": "./dist/sequencer.d.cts", "default": "./dist/sequencer.cjs" }
    },
    "./watch-plugin": {
      "import": { "types": "./dist/watch-plugin.d.ts", "default": "./dist/watch-plugin.js" },
      "require": { "types": "./dist/watch-plugin.d.cts", "default": "./dist/watch-plugin.cjs" }
    }
  },
  "files": [
    "dist",
    "jest-preset.js"
  ],
  "dependencies": {
    "@marginallyuseful/soll-native": "workspace:*"
  },
  "scripts": {
    "build": "node build.mjs",
    "test": "bun test",
    "test:oss": "SOLL_OSS=1 bun test --test-name-pattern oss --timeout 180000",
    "typecheck": "tsc"
  },
  "peerDependencies": {
    "@jest/test-sequencer": "^30.0.0",
    "jest": "^30.0.0"
  },
  "devDependencies": {
    "@jest/test-result": "^30.0.0",
    "@marginallyuseful/soll-build-tools": "workspace:*",
    "@types/node": "^20.0.0",
    "jest": "^30.0.0",
    "jest-watcher": "^30.0.0",
    "oxc-transform": "^0.126.0",
    "typescript": "^5.0.0"
  }
}
```

- [ ] **Step 4: Update `build.mjs` to produce dual-format output**

Replace the full contents of `packages/jest/build.mjs` with:

```js
#!/usr/bin/env node
/**
 * Build script for @soll/jest.
 *
 * 1. Rewrites `-/` root-relative import paths via shared build-tools
 * 2. Produces dual-format output:
 *    - ESM (.js) + sourcemap (.js.map) via oxc-transform
 *    - CJS (.cjs) via esbuild transform
 *    - Declarations (.d.ts + .d.cts) via oxc-transform isolatedDeclarations
 */

import { execSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join } from "node:path";
import { transformSync } from "oxc-transform";
import { getWorkspacePackages, rewriteImportPaths, transformToCjs } from "@marginallyuseful/soll-build-tools";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const distDir = resolve(__dirname, "dist");

/** Source files to transpile (excludes tests). */
const SOURCE_FILES = [
  "src/index.ts",
  "src/jest-preset.ts",
  "src/sequencer.ts",
  "src/watch-plugin.ts",
];

const workspacePackages = getWorkspacePackages(repoRoot);

// Ensure dist directory exists
if (!existsSync(distDir)) {
  mkdirSync(distDir, { recursive: true });
}

// Transpile each source file
for (const file of SOURCE_FILES) {
  const absPath = resolve(__dirname, file);
  const source = readFileSync(absPath, "utf8");

  // Rewrite -/ paths before transpilation
  const rootRelPath = "packages/jest/" + file;
  const rewritten = rewriteImportPaths(source, rootRelPath, repoRoot, workspacePackages);

  // ESM output + declarations via oxc-transform
  const result = transformSync(absPath, rewritten, {
    sourcemap: true,
    typescript: { declaration: true },
  });

  const stem = basename(file).replace(/\.ts$/, "");
  writeFileSync(join(distDir, stem + ".js"), result.code);
  if (result.map) {
    writeFileSync(join(distDir, stem + ".js.map"), JSON.stringify(result.map));
  }
  if (result.declaration) {
    writeFileSync(join(distDir, stem + ".d.ts"), result.declaration);
    writeFileSync(join(distDir, stem + ".d.cts"), result.declaration);
  }

  // CJS output via esbuild
  const cjsCode = transformToCjs(result.code, stem + ".js");
  writeFileSync(join(distDir, stem + ".cjs"), cjsCode);
}

// Ensure crates/napi/dist/index.d.ts exists (required by the -/ path alias at build time).
// This file is generated by `tsc` in crates/napi/ and is gitignored, so we build it
// on demand when missing to avoid requiring a separate napi build step.
const napiDir = resolve(__dirname, "..", "..", "crates", "napi");
const napiDts = resolve(napiDir, "dist", "index.d.ts");
if (!existsSync(napiDts)) {
  console.log("==> Generating crates/napi type declarations...");
  execSync("bunx tsc", { cwd: napiDir, stdio: "inherit" });
}

console.log("==> Build complete.");
```

- [ ] **Step 5: Build and verify output**

Run: `cd packages/jest && node build.mjs`

Then verify:

```bash
ls packages/jest/dist/
# Expected: index.cjs  index.d.cts  index.d.ts  index.js  index.js.map  jest-preset.cjs  jest-preset.d.cts  jest-preset.d.ts  jest-preset.js  jest-preset.js.map  sequencer.cjs  sequencer.d.cts  sequencer.d.ts  sequencer.js  sequencer.js.map  watch-plugin.cjs  watch-plugin.d.cts  watch-plugin.d.ts  watch-plugin.js  watch-plugin.js.map

# Verify jest-preset.cjs has CJS output with require/module.exports
head -10 packages/jest/dist/jest-preset.cjs
# Expected: contains `require` and `module.exports` or `exports`
```

- [ ] **Step 6: Commit**

```bash
git add packages/jest/src/jest-preset.ts packages/jest/jest-preset.js packages/jest/package.json packages/jest/build.mjs
git commit -m "feat(jest): dual-format build with conditional exports map

Converts jest-preset.ts source to ESM (createRequire for require.resolve).
Root jest-preset.js shim re-exports from dist via ESM."
```

---

### Task 5: Full build verification

**Files:** None (verification only)

- [ ] **Step 1: Clean all dist directories**

```bash
rm -rf packages/vitest/dist packages/bun/dist packages/jest/dist
```

- [ ] **Step 2: Run workspace build**

Run: `bun run build` from the repo root.

All three packages should build without errors.

- [ ] **Step 3: Verify ESM imports work**

Run from repo root:

```bash
node --input-type=module -e "
import { getAffectedTests } from './packages/vitest/dist/index.js';
console.log('vitest ESM: OK, exports:', typeof getAffectedTests);
"
```

```bash
node --input-type=module -e "
import { getAffectedTests } from './packages/bun/dist/index.js';
console.log('bun ESM: OK, exports:', typeof getAffectedTests);
"
```

```bash
node --input-type=module -e "
import { getAffectedTests } from './packages/jest/dist/index.js';
console.log('jest ESM: OK, exports:', typeof getAffectedTests);
"
```

Expected: Each prints `OK, exports: function`.

- [ ] **Step 4: Verify CJS requires work**

Run from repo root:

```bash
node -e "
const m = require('./packages/vitest/dist/index.cjs');
console.log('vitest CJS: OK, exports:', typeof m.getAffectedTests);
"
```

```bash
node -e "
const m = require('./packages/bun/dist/index.cjs');
console.log('bun CJS: OK, exports:', typeof m.getAffectedTests);
"
```

```bash
node -e "
const m = require('./packages/jest/dist/index.cjs');
console.log('jest CJS: OK, exports:', typeof m.getAffectedTests);
"
```

Expected: Each prints `OK, exports: function`.

- [ ] **Step 5: Verify jest-preset CJS loads correctly**

```bash
node -e "
const preset = require('./packages/jest/dist/jest-preset.cjs');
console.log('jest-preset CJS: OK, keys:', Object.keys(preset.default || preset));
"
```

Expected: Prints keys including `testSequencer` and `watchPlugins`.
