# Webpack Integration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `@marginallyuseful/soll-webpack`, a webpack 5 plugin that extracts chunk-to-source mappings from the compilation module graph and writes them to the soll bundler plugin store.

**Architecture:** Webpack plugin that hooks into `compiler.hooks.afterEmit` to iterate `compilation.chunks`, extract modules via `chunkGraph.getChunkModules()`, normalize absolute paths to git-root-relative, and commit via `soll.addNode()`/`addEdge()`/`commit("bundler")`. Same plugin-scoped API the Vite plugin uses — no Rust changes needed.

**Tech Stack:** TypeScript, bun:test, `@marginallyuseful/soll-native` NAPI bindings, per-package `build.mjs` for dual-format output.

**Spec:** `docs/superpowers/specs/2026-04-25-webpack-integration-design.md`

---

## File Structure

```
packages/webpack/
  src/
    path-utils.ts                    — toGitRelative(), isInsideRoot(), stripQuery()
    index.ts                         — SollWebpackPlugin class
    __tests__/
      path-utils.test.ts             — Unit tests for path normalization + query stripping
      index.test.ts                  — Mock compilation + mock NAPI, end-to-end extraction
  build.mjs                          — Dual-format build script (ESM + CJS + declarations)
  package.json
  tsconfig.json
  README.md
```

---

### Task 1: Package scaffolding

**Files:**
- Create: `packages/webpack/package.json`
- Create: `packages/webpack/tsconfig.json`
- Create: `packages/webpack/README.md`
- Create: `packages/webpack/build.mjs`

- [ ] **Step 1: Create package.json**

```json
{
  "name": "@marginallyuseful/soll-webpack",
  "version": "0.1.0",
  "description": "Webpack plugin for soll — extracts chunk-to-source mappings for browser test selection",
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
  "scripts": {
    "build": "node build.mjs",
    "test": "bun test",
    "typecheck": "tsc --noEmit"
  },
  "dependencies": {
    "@marginallyuseful/soll-native": "workspace:*"
  },
  "devDependencies": {
    "@marginallyuseful/soll-build-tools": "workspace:*",
    "oxc-transform": "^0.126.0",
    "typescript": "^5.0.0",
    "webpack": "^5.0.0"
  },
  "peerDependencies": {
    "webpack": ">=5.0.0"
  }
}
```

- [ ] **Step 2: Create tsconfig.json**

```json
{
  "extends": "../../tsconfig.base.json",
  "compilerOptions": {
    "target": "ESNext",
    "module": "ESNext",
    "moduleResolution": "bundler",
    "outDir": "dist",
    "noEmit": true,
    "isolatedDeclarations": true,
    "allowImportingTsExtensions": true,
    "types": ["bun-types"],
    "paths": {
      "-/*": ["../../*"]
    }
  },
  "include": ["src"],
  "exclude": ["node_modules", "dist"]
}
```

- [ ] **Step 3: Create build.mjs**

```js
#!/usr/bin/env node
/**
 * Build script for @marginallyuseful/soll-webpack.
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
import {
  getWorkspacePackages,
  rewriteImportPaths,
  transformToCjs,
} from "@marginallyuseful/soll-build-tools";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const distDir = resolve(__dirname, "dist");

/** Source files to transpile (excludes tests). */
const SOURCE_FILES = [
  "src/index.ts",
  "src/path-utils.ts",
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
  const rootRelPath = "packages/webpack/" + file;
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
const napiDir = resolve(__dirname, "..", "..", "crates", "napi");
const napiDts = resolve(napiDir, "dist", "index.d.ts");
if (!existsSync(napiDts)) {
  console.log("==> Generating crates/napi type declarations...");
  execSync("bunx tsc", { cwd: napiDir, stdio: "inherit" });
}

console.log("==> Build complete.");
```

- [ ] **Step 4: Create README.md**

```markdown
# @marginallyuseful/soll-webpack

Webpack 5 plugin for soll — extracts chunk-to-source mappings for browser test selection.

## Usage

```js
// webpack.config.js
const SollWebpackPlugin = require("@marginallyuseful/soll-webpack");

module.exports = {
  plugins: [new SollWebpackPlugin()],
};
```

## How it works

1. Hooks into `compiler.hooks.afterEmit` after webpack writes output
2. Iterates `compilation.chunks` and extracts modules via `chunkGraph.getChunkModules()`
3. Normalizes absolute module paths to git-root-relative paths
4. Writes chunk-to-source mappings to the soll bundler plugin store

The `@marginallyuseful/soll-playwright` fixture reads these mappings for test selection.

## Options

| Option | Type | Default | Description |
|--------|------|---------|-------------|
| `root` | `string` | auto-detect | Git root override |
```

- [ ] **Step 5: Install dependencies**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun install`

Expected: lockfile updated with new workspace package.

- [ ] **Step 6: Commit**

```bash
git add packages/webpack/package.json packages/webpack/tsconfig.json packages/webpack/README.md packages/webpack/build.mjs bun.lock
git commit -m "chore: scaffold @marginallyuseful/soll-webpack package"
```

---

### Task 2: Path utilities

**Files:**
- Create: `packages/webpack/src/__tests__/path-utils.test.ts`
- Create: `packages/webpack/src/path-utils.ts`

- [ ] **Step 1: Write the failing tests**

Create `packages/webpack/src/__tests__/path-utils.test.ts`:

```ts
import { describe, test, expect } from "bun:test";
import { toGitRelative, isInsideRoot, stripQuery } from "../path-utils.ts";

describe("toGitRelative", () => {
  test("converts absolute path to git-root-relative", () => {
    expect(toGitRelative("/repo/src/cart.ts", "/repo")).toBe("src/cart.ts");
  });

  test("handles nested paths", () => {
    expect(toGitRelative("/repo/src/pages/checkout.tsx", "/repo")).toBe("src/pages/checkout.tsx");
  });

  test("normalizes backslashes to forward slashes", () => {
    expect(toGitRelative("/repo\\src\\cart.ts", "/repo")).toBe("src/cart.ts");
  });

  test("returns null for paths outside git root", () => {
    expect(toGitRelative("/other/file.ts", "/repo")).toBeNull();
  });

  test("returns null for partial prefix match", () => {
    expect(toGitRelative("/repo-other/file.ts", "/repo")).toBeNull();
  });
});

describe("isInsideRoot", () => {
  test("returns true for paths inside root", () => {
    expect(isInsideRoot("/repo/src/cart.ts", "/repo")).toBe(true);
  });

  test("returns false for node_modules", () => {
    expect(isInsideRoot("/repo/node_modules/react/index.js", "/repo")).toBe(false);
  });

  test("returns false for nested node_modules", () => {
    expect(isInsideRoot("/repo/packages/app/node_modules/lib/index.js", "/repo")).toBe(false);
  });

  test("returns false for paths outside root", () => {
    expect(isInsideRoot("/other/file.ts", "/repo")).toBe(false);
  });
});

describe("stripQuery", () => {
  test("strips query string from path", () => {
    expect(stripQuery("/repo/src/App.tsx?type=style")).toBe("/repo/src/App.tsx");
  });

  test("strips query string with multiple params", () => {
    expect(stripQuery("/repo/src/image.png?width=100&height=50")).toBe("/repo/src/image.png");
  });

  test("returns path unchanged when no query string", () => {
    expect(stripQuery("/repo/src/App.tsx")).toBe("/repo/src/App.tsx");
  });

  test("handles empty query string", () => {
    expect(stripQuery("/repo/src/App.tsx?")).toBe("/repo/src/App.tsx");
  });
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/webpack/src/__tests__/path-utils.test.ts`

Expected: FAIL — `toGitRelative`, `isInsideRoot`, `stripQuery` not found.

- [ ] **Step 3: Write the implementation**

Create `packages/webpack/src/path-utils.ts`:

```ts
/**
 * Path normalization utilities for the webpack plugin.
 *
 * Converts webpack module resource paths (absolute paths with optional
 * query strings) to git-root-relative paths with forward slashes,
 * consistent with soll's path model.
 */

/**
 * Converts an absolute path to a git-root-relative path with forward slashes.
 * Returns null if the path is outside the git root.
 */
export function toGitRelative(absolutePath: string, gitRoot: string): string | null {
  const normalized = absolutePath.split("\\").join("/");
  const normalizedRoot = gitRoot.split("\\").join("/");
  if (!normalized.startsWith(normalizedRoot + "/") && normalized !== normalizedRoot) {
    return null;
  }
  return normalized.slice(normalizedRoot.length + 1);
}

/**
 * Returns true if the path is inside the git root and not in node_modules.
 */
export function isInsideRoot(absolutePath: string, gitRoot: string): boolean {
  const rel = toGitRelative(absolutePath, gitRoot);
  if (rel === null) return false;
  if (rel.includes("node_modules/")) return false;
  return true;
}

/**
 * Strips the query string from a webpack module resource path.
 *
 * Webpack loaders append query strings to module paths (e.g.,
 * `src/App.tsx?type=style`). These must be removed before path
 * normalization.
 */
export function stripQuery(resource: string): string {
  const idx = resource.indexOf("?");
  return idx === -1 ? resource : resource.slice(0, idx);
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/webpack/src/__tests__/path-utils.test.ts`

Expected: All 12 tests PASS.

- [ ] **Step 5: Format**

Run: `cd /Users/mario.nebl/Development/personal/soll && bunx oxfmt packages/webpack/src/path-utils.ts packages/webpack/src/__tests__/path-utils.test.ts`

- [ ] **Step 6: Commit**

```bash
git add packages/webpack/src/path-utils.ts packages/webpack/src/__tests__/path-utils.test.ts
git commit -m "feat(webpack): add path normalization and query string stripping"
```

---

### Task 3: Webpack plugin

**Files:**
- Create: `packages/webpack/src/__tests__/index.test.ts`
- Create: `packages/webpack/src/index.ts`

- [ ] **Step 1: Write the failing tests**

Create `packages/webpack/src/__tests__/index.test.ts`:

```ts
/**
 * Tests for the soll webpack plugin.
 *
 * These tests validate the plugin's extraction logic without
 * requiring a real webpack build. We call the afterEmit hook
 * directly with mock compilation objects.
 */

import { describe, test, expect, mock, beforeEach } from "bun:test";

// Mock the NAPI bindings before importing the plugin.
let capturedNodes: Array<{ path: string; options: any }> = [];
let capturedEdges: Array<{ from: string; to: string; options: any }> = [];
let committedPlugins: string[] = [];

mock.module("-/crates/napi/src/index.ts", () => ({
  getGitRoot: (_dir?: string) => "/repo",
  Soll: class {
    addNode(path: string, options: any) {
      capturedNodes.push({ path, options });
    }
    addEdge(from: string, to: string, options: any) {
      capturedEdges.push({ from, to, options });
    }
    commit(pluginName: string) {
      committedPlugins.push(pluginName);
    }
  },
}));

// Import after mock registration so the plugin picks up mocks.
const { default: SollWebpackPlugin } = await import("../index.ts");

/** Creates a mock webpack module with a resource path. */
function normalModule(resource: string) {
  return { resource };
}

/** Creates a mock ConcatenatedModule with inner modules. */
function concatenatedModule(resources: string[]) {
  return {
    modules: resources.map((r) => ({ resource: r })),
  };
}

/** Creates a mock module without a resource (ExternalModule, RawModule, etc.). */
function externalModule() {
  return {};
}

/** Creates a mock webpack compilation object. */
function fakeCompilation(options: {
  outputPath?: string;
  chunks: Array<{
    files: Set<string>;
    modules: any[];
  }>;
  assets?: Record<string, { source: () => string }>;
}) {
  const { outputPath = "/repo/dist", chunks, assets = {} } = options;

  // Build default assets from chunk files if not explicitly provided
  const resolvedAssets = { ...assets };
  for (const chunk of chunks) {
    for (const file of chunk.files) {
      if (!(file in resolvedAssets)) {
        resolvedAssets[file] = { source: () => `// ${file} content` };
      }
    }
  }

  const chunkModulesMap = new Map();
  const compilationChunks = new Set();

  for (const chunk of chunks) {
    const chunkObj = { files: chunk.files };
    compilationChunks.add(chunkObj);
    chunkModulesMap.set(chunkObj, chunk.modules);
  }

  return {
    outputOptions: { path: outputPath },
    chunks: compilationChunks,
    chunkGraph: {
      getChunkModules(chunk: any) {
        return chunkModulesMap.get(chunk) ?? [];
      },
    },
    getAsset(name: string) {
      const asset = resolvedAssets[name];
      return asset ? { source: asset } : undefined;
    },
  };
}

/** Creates a mock webpack compiler that captures the afterEmit hook. */
function fakeCompiler(compilation: any) {
  let afterEmitCallback: ((compilation: any, cb: () => void) => void) | null = null;

  const compiler = {
    options: { output: { path: compilation.outputOptions.path } },
    hooks: {
      afterEmit: {
        tapAsync(_name: string, fn: (compilation: any, cb: () => void) => void) {
          afterEmitCallback = fn;
        },
      },
    },
    /** Triggers the afterEmit hook. Returns a promise that resolves when the callback fires. */
    triggerAfterEmit(): Promise<void> {
      return new Promise<void>((resolve, reject) => {
        if (!afterEmitCallback) {
          reject(new Error("afterEmit not registered"));
          return;
        }
        afterEmitCallback(compilation, () => resolve());
      });
    },
  };

  return compiler;
}

describe("SollWebpackPlugin", () => {
  beforeEach(() => {
    capturedNodes = [];
    capturedEdges = [];
    committedPlugins = [];
  });

  test("extracts chunk-to-source mappings from compilation", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/checkout-a1b2.js"]),
          modules: [
            normalModule("/repo/src/pages/checkout.tsx"),
            normalModule("/repo/src/lib/cart.ts"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    expect(capturedNodes[0]!.path).toBe("dist/assets/checkout-a1b2.js");
    expect(capturedNodes[0]!.options.plugin).toBe("bundler");
    expect(capturedNodes[0]!.options.annotations.type).toBe("chunk");
    expect(capturedNodes[0]!.options.annotations.contentHash).toHaveLength(16);

    const edgeTos = capturedEdges.map((e) => e.to);
    expect(edgeTos).toContain("src/pages/checkout.tsx");
    expect(edgeTos).toContain("src/lib/cart.ts");
    for (const edge of capturedEdges) {
      expect(edge.from).toBe("dist/assets/checkout-a1b2.js");
      expect(edge.options.plugin).toBe("bundler");
    }

    expect(committedPlugins).toEqual(["bundler"]);
  });

  test("filters node_modules from source files", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/vendor-c3d4.js"]),
          modules: [
            normalModule("/repo/src/app.ts"),
            normalModule("/repo/node_modules/react/index.js"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    const edgeTos = capturedEdges.map((e) => e.to);
    expect(edgeTos).toEqual(["src/app.ts"]);
  });

  test("skips chunks with only external modules", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/vendor.js"]),
          modules: [
            normalModule("/repo/node_modules/react/index.js"),
            normalModule("/repo/node_modules/react-dom/index.js"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(0);
    expect(capturedEdges).toHaveLength(0);
  });

  test("skips non-.js chunk files", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/style.css"]),
          modules: [normalModule("/repo/src/styles.css")],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(0);
    expect(capturedEdges).toHaveLength(0);
  });

  test("handles multiple chunks in one compilation", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/checkout.js"]),
          modules: [normalModule("/repo/src/checkout.ts")],
        },
        {
          files: new Set(["assets/cart.js"]),
          modules: [normalModule("/repo/src/cart.ts")],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(2);
    const paths = capturedNodes.map((n) => n.path).sort();
    expect(paths).toEqual(["dist/assets/cart.js", "dist/assets/checkout.js"]);
    expect(committedPlugins).toEqual(["bundler"]);
  });

  test("content hash differs for different chunk content", async () => {
    const compilation1 = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/a.js"]),
          modules: [normalModule("/repo/src/a.ts")],
        },
      ],
      assets: { "assets/a.js": { source: () => "version_1()" } },
    });

    const plugin1 = new SollWebpackPlugin({ root: "/repo" });
    const compiler1 = fakeCompiler(compilation1);
    plugin1.apply(compiler1 as any);
    await compiler1.triggerAfterEmit();
    const hash1 = capturedNodes[0]!.options.annotations.contentHash;

    capturedNodes = [];
    capturedEdges = [];
    committedPlugins = [];

    const compilation2 = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/a.js"]),
          modules: [normalModule("/repo/src/a.ts")],
        },
      ],
      assets: { "assets/a.js": { source: () => "version_2()" } },
    });

    const plugin2 = new SollWebpackPlugin({ root: "/repo" });
    const compiler2 = fakeCompiler(compilation2);
    plugin2.apply(compiler2 as any);
    await compiler2.triggerAfterEmit();
    const hash2 = capturedNodes[0]!.options.annotations.contentHash;

    expect(hash1).not.toEqual(hash2);
  });

  test("strips query strings from module resources", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/app.js"]),
          modules: [
            normalModule("/repo/src/App.tsx?type=style"),
            normalModule("/repo/src/utils.ts"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    const edgeTos = capturedEdges.map((e) => e.to);
    expect(edgeTos).toContain("src/App.tsx");
    expect(edgeTos).toContain("src/utils.ts");
    expect(edgeTos).not.toContain("src/App.tsx?type=style");
  });

  test("extracts source files from ConcatenatedModule inner modules", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/bundle.js"]),
          modules: [
            concatenatedModule(["/repo/src/a.ts", "/repo/src/b.ts"]),
            normalModule("/repo/src/c.ts"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    const edgeTos = capturedEdges.map((e) => e.to).sort();
    expect(edgeTos).toEqual(["src/a.ts", "src/b.ts", "src/c.ts"]);
  });

  test("skips modules without resource property", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/app.js"]),
          modules: [
            normalModule("/repo/src/app.ts"),
            externalModule(),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    const edgeTos = capturedEdges.map((e) => e.to);
    expect(edgeTos).toEqual(["src/app.ts"]);
  });

  test("commit('bundler') is called after all nodes and edges", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/app.js"]),
          modules: [normalModule("/repo/src/app.ts")],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(committedPlugins).toEqual(["bundler"]);
  });

  test("is no-op when compilation has no chunks with source files", async () => {
    const compilation = fakeCompilation({ chunks: [] });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(0);
    expect(capturedEdges).toHaveLength(0);
  });
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/webpack/src/__tests__/index.test.ts`

Expected: FAIL — `SollWebpackPlugin` not found.

- [ ] **Step 3: Write the implementation**

Create `packages/webpack/src/index.ts`:

```ts
/**
 * @soll/webpack — Webpack 5 plugin for soll.
 *
 * Extracts chunk-to-source file mappings from webpack's compilation
 * module graph and writes a bundler plugin snapshot for browser test
 * selection. The snapshot is consumed by the Playwright fixture via
 * `enable("playwright")`.
 */

import { createHash } from "crypto";
import { Soll, getGitRoot } from "-/crates/napi/src/index.ts";
import type { SollInstance } from "-/crates/napi/src/index.ts";
import { toGitRelative, stripQuery } from "./path-utils.ts";
import * as path from "path";

/** Configuration for the soll webpack plugin. */
export interface SollWebpackConfig {
  /** Git root override (auto-detected if omitted). */
  root?: string;
}

/**
 * Webpack 5 plugin for soll — extracts chunk-to-source mappings from the
 * compilation module graph and commits them as bundler plugin data for
 * browser test selection.
 *
 * @example
 * ```js
 * const SollWebpackPlugin = require("@marginallyuseful/soll-webpack");
 * module.exports = { plugins: [new SollWebpackPlugin()] };
 * ```
 */
export default class SollWebpackPlugin {
  private config: SollWebpackConfig;

  constructor(config: SollWebpackConfig = {}) {
    this.config = config;
  }

  apply(compiler: any): void {
    compiler.hooks.afterEmit.tapAsync("soll", (compilation: any, callback: () => void) => {
      try {
        this.processCompilation(compiler, compilation);
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(`[soll] plugin disabled: ${msg}`);
      }
      callback();
    });
  }

  private processCompilation(compiler: any, compilation: any): void {
    const outputPath: string = compilation.outputOptions.path ?? compiler.options.output?.path;
    if (!outputPath) return;

    const gitRoot = this.config.root ?? getGitRoot(outputPath);
    if (!gitRoot) return;

    const sollInstance: SollInstance = new Soll({
      root: gitRoot,
      include: [],
      enable: ["bundler"],
    });

    for (const chunk of compilation.chunks) {
      for (const fileName of chunk.files) {
        if (!fileName.endsWith(".js")) continue;

        const asset = compilation.getAsset(fileName);
        if (!asset?.source) continue;

        const content: string =
          typeof asset.source.source === "function" ? asset.source.source() : String(asset.source);

        const absChunkPath = path.resolve(outputPath, fileName);
        const chunkPath = toGitRelative(absChunkPath, gitRoot);
        if (!chunkPath) continue;

        const hash = createHash("sha256").update(content).digest();
        const contentHash = Buffer.from(hash.subarray(0, 8)).toString("hex");

        const sourceFiles: string[] = [];
        const seen = new Set<string>();
        const modules: any[] = compilation.chunkGraph.getChunkModules(chunk);

        for (const mod of modules) {
          this.collectResources(mod, gitRoot, seen, sourceFiles);
        }

        if (sourceFiles.length === 0) continue;

        sollInstance.addNode(chunkPath, {
          plugin: "bundler",
          annotations: { type: "chunk", contentHash },
        });

        for (const sourcePath of sourceFiles) {
          sollInstance.addEdge(chunkPath, sourcePath, { plugin: "bundler" });
        }
      }
    }

    sollInstance.commit("bundler");
  }

  /**
   * Extracts git-root-relative source file paths from a webpack module.
   *
   * Handles NormalModule (has `.resource`), ConcatenatedModule (has `.modules`
   * with inner modules), and skips ExternalModule/RawModule (no `.resource`).
   */
  private collectResources(
    mod: any,
    gitRoot: string,
    seen: Set<string>,
    sourceFiles: string[],
  ): void {
    // ConcatenatedModule: iterate inner modules
    if (mod.modules && typeof mod.modules[Symbol.iterator] === "function") {
      for (const innerMod of mod.modules) {
        this.collectResources(innerMod, gitRoot, seen, sourceFiles);
      }
      return;
    }

    // NormalModule: extract .resource
    if (!mod.resource) return;

    const cleaned = stripQuery(mod.resource);
    const rel = toGitRelative(cleaned, gitRoot);
    if (rel === null) return;
    if (rel.includes("node_modules/")) return;
    if (seen.has(rel)) return;

    seen.add(rel);
    sourceFiles.push(rel);
  }
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/webpack/src/__tests__/index.test.ts`

Expected: All 10 tests PASS.

- [ ] **Step 5: Format**

Run: `cd /Users/mario.nebl/Development/personal/soll && bunx oxfmt packages/webpack/src/index.ts packages/webpack/src/__tests__/index.test.ts`

- [ ] **Step 6: Commit**

```bash
git add packages/webpack/src/index.ts packages/webpack/src/__tests__/index.test.ts
git commit -m "feat(webpack): add SollWebpackPlugin for chunk-to-source extraction"
```

---

### Task 4: Build and verify

**Files:** None (verification only).

- [ ] **Step 1: Run all webpack tests**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/webpack/`

Expected: All tests pass (12 path-utils + 10 plugin = 22 total).

- [ ] **Step 2: Typecheck**

Run: `cd /Users/mario.nebl/Development/personal/soll && cd packages/webpack && bun run typecheck`

Expected: No errors.

- [ ] **Step 3: Build**

Run: `cd /Users/mario.nebl/Development/personal/soll && cd packages/webpack && bun run build`

Expected: `dist/` created with `.js`, `.cjs`, `.d.ts`, `.d.cts` files for `index` and `path-utils`.

- [ ] **Step 4: Run full workspace verification**

Run: `cd /Users/mario.nebl/Development/personal/soll && cargo xtask verify`

Expected: All existing tests still pass, no clippy warnings, no format issues. The new package builds, typechecks, and tests pass alongside all existing packages.

- [ ] **Step 5: Commit any fixups if needed**

If verification reveals issues, fix and commit with:

```bash
git commit -m "fix(webpack): resolve verification issues"
```
