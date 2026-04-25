# Turbopack Integration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `@marginallyuseful/soll-turbopack`, a post-build sourcemap scanner that extracts chunk→source mappings from Turbopack production builds and writes them to the soll bundler plugin store.

**Architecture:** Scan `.next/` for JS files, follow `sourceMappingURL` comments to find `.map` files, parse `sources[]` arrays, strip `turbopack:///[project]/` prefixes, filter out framework/runtime/vendor entries, and write the mappings via `soll.addNode()`/`addEdge()`/`commit("bundler")`. Same plugin-scoped API the Vite plugin uses — no Rust changes needed.

**Tech Stack:** TypeScript, bun:test, `@marginallyuseful/soll-native` NAPI bindings, `soll-build` CLI for dual-format output.

**Spec:** `docs/superpowers/specs/2026-04-24-turbopack-integration-design.md`

**Branch:** `feat/turbopack-integration` (stacked on `browser-test-selection-dx-plan`)

---

## File Structure

```
packages/turbopack/
  src/
    path-normalize.ts                — normalizeTurbopackSource(), isUserSource()
    scanner.ts                       — findChunksWithMaps(), extractSources(), scanBuildDir()
    index.ts                         — scanTurbopack() public API + CLI entry point
    __tests__/
      path-normalize.test.ts         — Unit tests for prefix stripping and filtering
      scanner.test.ts                — Mock filesystem + mock Soll, end-to-end extraction
  package.json
  tsconfig.json
  README.md
```

---

### Task 1: Package scaffolding

**Files:**
- Create: `packages/turbopack/package.json`
- Create: `packages/turbopack/tsconfig.json`
- Create: `packages/turbopack/README.md`

- [ ] **Step 1: Create package.json**

```json
{
  "name": "@marginallyuseful/soll-turbopack",
  "version": "0.1.0",
  "description": "Turbopack integration for soll — scans production builds for chunk-to-source mappings",
  "type": "module",
  "main": "./dist/index.cjs",
  "module": "./dist/index.js",
  "types": "./dist/index.d.ts",
  "bin": {
    "soll-turbopack": "./cli.mjs"
  },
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
    "build": "node ../../packages/build-tools/cli.mjs",
    "test": "bun test",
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
  "build": {
    "files": [
      "src/index.ts",
      "src/scanner.ts",
      "src/path-normalize.ts"
    ]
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

- [ ] **Step 3: Create README.md**

```markdown
# @marginallyuseful/soll-turbopack

Turbopack integration for soll — scans production builds for chunk-to-source mappings.

## Usage

### CLI (CI pipelines)

\`\`\`bash
next build
soll-turbopack .next/
npx playwright test
\`\`\`

### Programmatic

\`\`\`typescript
import { scanTurbopack } from "@marginallyuseful/soll-turbopack";

scanTurbopack({ buildDir: ".next" });
\`\`\`

## How it works

1. Walks the `.next/` build output for JS files with sourcemaps
2. Parses each sourcemap's `sources[]` array
3. Strips `turbopack:///[project]/` prefixes, filters framework/runtime/vendor entries
4. Writes chunk→source mappings to the soll bundler plugin store

The `@marginallyuseful/soll-playwright` fixture reads these mappings for test selection.

## Requirements

Set `productionBrowserSourceMaps: true` in `next.config` for client-side sourcemaps.
Server-side chunks always have sourcemaps regardless of this setting.
```

- [ ] **Step 4: Create CLI entry point**

Create `packages/turbopack/cli.mjs`:

```js
#!/usr/bin/env node
import { scanTurbopack } from "./dist/index.js";

const buildDir = process.argv[2] || ".next";

try {
  scanTurbopack({ buildDir });
} catch (err) {
  console.error(`soll-turbopack: ${err.message}`);
  process.exit(1);
}
```

- [ ] **Step 5: Install dependencies**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun install`

Expected: lockfile updated with new workspace package.

- [ ] **Step 6: Commit**

```bash
git add packages/turbopack/package.json packages/turbopack/tsconfig.json packages/turbopack/README.md packages/turbopack/cli.mjs bun.lock
git commit -m "chore: scaffold @marginallyuseful/soll-turbopack package"
```

---

### Task 2: Path normalization

**Files:**
- Create: `packages/turbopack/src/__tests__/path-normalize.test.ts`
- Create: `packages/turbopack/src/path-normalize.ts`

- [ ] **Step 1: Write the failing tests**

Create `packages/turbopack/src/__tests__/path-normalize.test.ts`:

```ts
import { describe, test, expect } from "bun:test";
import { normalizeTurbopackSource, isUserSource } from "../path-normalize.ts";

describe("normalizeTurbopackSource", () => {
  test("strips turbopack:///[project]/ prefix", () => {
    expect(normalizeTurbopackSource("turbopack:///[project]/src/app.tsx")).toBe("src/app.tsx");
  });

  test("handles nested paths", () => {
    expect(normalizeTurbopackSource("turbopack:///[project]/src/lib/format.ts")).toBe(
      "src/lib/format.ts",
    );
  });

  test("discards [next] framework sources", () => {
    expect(
      normalizeTurbopackSource("turbopack:///[next]/dist/compiled/react/index.js"),
    ).toBeNull();
  });

  test("discards [turbopack] runtime sources", () => {
    expect(normalizeTurbopackSource("turbopack:///[turbopack]/runtime.js")).toBeNull();
  });

  test("strips __nextjs-internal-proxy.mjs suffix", () => {
    expect(
      normalizeTurbopackSource(
        "turbopack:///[project]/src/components/Card.tsx/__nextjs-internal-proxy.mjs",
      ),
    ).toBe("src/components/Card.tsx");
  });

  test("discards query-string-only sources", () => {
    expect(normalizeTurbopackSource("?5cc3")).toBeNull();
  });

  test("discards sources without turbopack prefix", () => {
    expect(normalizeTurbopackSource("./src/app.tsx")).toBeNull();
  });

  test("preserves monorepo-relative paths", () => {
    expect(
      normalizeTurbopackSource("turbopack:///[project]/sites/landing/src/app/page.tsx"),
    ).toBe("sites/landing/src/app/page.tsx");
  });
});

describe("isUserSource", () => {
  test("accepts normal source paths", () => {
    expect(isUserSource("src/app.tsx")).toBe(true);
  });

  test("rejects node_modules paths", () => {
    expect(isUserSource("node_modules/react/index.js")).toBe(false);
  });

  test("rejects nested node_modules paths", () => {
    expect(isUserSource("packages/app/node_modules/lib/index.js")).toBe(false);
  });
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/turbopack/src/__tests__/path-normalize.test.ts`

Expected: FAIL — `normalizeTurbopackSource` and `isUserSource` not found.

- [ ] **Step 3: Write the implementation**

Create `packages/turbopack/src/path-normalize.ts`:

```ts
/**
 * Path normalization for Turbopack sourcemap sources.
 *
 * Turbopack sourcemaps use protocol-prefixed paths in their `sources[]` arrays.
 * This module strips the prefixes and filters out framework/runtime/vendor entries,
 * producing git-root-relative paths that match soll's path model.
 */

/** Prefix for user/project files in Turbopack sourcemaps. */
const PROJECT_PREFIX = "turbopack:///[project]/";

/** Virtual module suffix added by Next.js for RSC client component proxies. */
const PROXY_SUFFIX = "/__nextjs-internal-proxy.mjs";

/**
 * Normalizes a Turbopack sourcemap source entry to a git-root-relative path.
 * Returns null if the source should be discarded (framework, runtime, or virtual module).
 */
export function normalizeTurbopackSource(source: string): string | null {
  if (source.startsWith("?")) return null;
  if (!source.startsWith(PROJECT_PREFIX)) return null;

  let path = source.slice(PROJECT_PREFIX.length);

  if (path.endsWith(PROXY_SUFFIX)) {
    path = path.slice(0, -PROXY_SUFFIX.length);
  }

  return path;
}

/**
 * Returns true if the normalized path is a user source file.
 * Rejects paths inside node_modules directories.
 */
export function isUserSource(normalizedPath: string): boolean {
  return !normalizedPath.includes("node_modules/");
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/turbopack/src/__tests__/path-normalize.test.ts`

Expected: All 8 tests PASS.

- [ ] **Step 5: Format**

Run: `cd /Users/mario.nebl/Development/personal/soll && bunx oxfmt packages/turbopack/src/path-normalize.ts packages/turbopack/src/__tests__/path-normalize.test.ts`

- [ ] **Step 6: Commit**

```bash
git add packages/turbopack/src/path-normalize.ts packages/turbopack/src/__tests__/path-normalize.test.ts
git commit -m "feat(turbopack): add path normalization for turbopack sourcemaps"
```

---

### Task 3: Scanner

**Files:**
- Create: `packages/turbopack/src/__tests__/scanner.test.ts`
- Create: `packages/turbopack/src/scanner.ts`

- [ ] **Step 1: Write the failing tests**

Create `packages/turbopack/src/__tests__/scanner.test.ts`:

```ts
import { describe, test, expect, beforeEach, mock } from "bun:test";
import { scanBuildDir } from "../scanner.ts";

/** In-memory filesystem for testing. */
type MockFs = Map<string, string>;

function createMockFs(files: Record<string, string>): MockFs {
  return new Map(Object.entries(files));
}

/** Adapts a MockFs into the file reader interface expected by scanBuildDir. */
function mockFileReader(fs: MockFs) {
  return {
    readFile(path: string): string | null {
      return fs.get(path) ?? null;
    },
    readDir(dir: string): Array<{ name: string; isDirectory: boolean }> {
      const prefix = dir.endsWith("/") ? dir : dir + "/";
      const entries = new Map<string, boolean>();
      for (const key of fs.keys()) {
        if (!key.startsWith(prefix)) continue;
        const rest = key.slice(prefix.length);
        const slash = rest.indexOf("/");
        if (slash === -1) {
          entries.set(rest, false);
        } else {
          entries.set(rest.slice(0, slash), true);
        }
      }
      return [...entries.entries()].map(([name, isDir]) => ({
        name,
        isDirectory: isDir,
      }));
    },
    exists(path: string): boolean {
      return fs.has(path);
    },
  };
}

/** Standard sourcemap with turbopack-prefixed sources. */
function turbopackMap(sources: string[]): string {
  return JSON.stringify({ version: 3, sources, mappings: "" });
}

/** Index-format sourcemap with sections. */
function indexMap(sectionSources: string[][]): string {
  return JSON.stringify({
    version: 3,
    sections: sectionSources.map((sources) => ({
      offset: { line: 0, column: 0 },
      map: { version: 3, sources, mappings: "" },
    })),
  });
}

/** JS file content with a sourceMappingURL comment. */
function jsWithMapUrl(code: string, mapFileName: string): string {
  return `${code}\n//# sourceMappingURL=${mapFileName}`;
}

describe("scanBuildDir", () => {
  test("extracts single chunk with turbopack sources", () => {
    const fs = createMockFs({
      ".next/static/chunks/abc123.js": jsWithMapUrl("console.log('app')", "abc123.js.map"),
      ".next/static/chunks/abc123.js.map": turbopackMap([
        "turbopack:///[project]/src/app.tsx",
        "turbopack:///[project]/src/lib/utils.ts",
        "turbopack:///[next]/dist/compiled/react/index.js",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.chunkPath).toBe(".next/static/chunks/abc123.js");
    expect(result[0]!.sourceFiles).toEqual(["src/app.tsx", "src/lib/utils.ts"]);
    expect(result[0]!.contentHash).toHaveLength(16); // 8 bytes as hex
  });

  test("follows sourceMappingURL with different filename (split naming)", () => {
    const fs = createMockFs({
      ".next/static/chunks/550c83a2.js": jsWithMapUrl("chunk()", "5371d7a0.js.map"),
      ".next/static/chunks/5371d7a0.js.map": turbopackMap([
        "turbopack:///[project]/src/components/Card.tsx",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/components/Card.tsx"]);
  });

  test("handles index-format sourcemaps", () => {
    const fs = createMockFs({
      ".next/server/app/page.js": jsWithMapUrl("page()", "page.js.map"),
      ".next/server/app/page.js.map": indexMap([
        ["turbopack:///[project]/src/app/page.tsx"],
        ["turbopack:///[project]/src/lib/data.ts"],
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/app/page.tsx", "src/lib/data.ts"]);
  });

  test("skips chunks with only framework/runtime sources", () => {
    const fs = createMockFs({
      ".next/static/chunks/framework.js": jsWithMapUrl("react()", "framework.js.map"),
      ".next/static/chunks/framework.js.map": turbopackMap([
        "turbopack:///[next]/dist/compiled/react/index.js",
        "turbopack:///[turbopack]/runtime.js",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(0);
  });

  test("filters node_modules from sources", () => {
    const fs = createMockFs({
      ".next/static/chunks/vendor.js": jsWithMapUrl("vendor()", "vendor.js.map"),
      ".next/static/chunks/vendor.js.map": turbopackMap([
        "turbopack:///[project]/src/app.tsx",
        "turbopack:///[project]/node_modules/react/index.js",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/app.tsx"]);
  });

  test("handles multiple chunks across directories", () => {
    const fs = createMockFs({
      ".next/static/chunks/client.js": jsWithMapUrl("client()", "client.js.map"),
      ".next/static/chunks/client.js.map": turbopackMap([
        "turbopack:///[project]/src/components/Card.tsx",
      ]),
      ".next/server/chunks/server.js": jsWithMapUrl("server()", "server.js.map"),
      ".next/server/chunks/server.js.map": turbopackMap([
        "turbopack:///[project]/src/lib/data.ts",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(2);
    const paths = result.map((r) => r.chunkPath).sort();
    expect(paths).toEqual([
      ".next/server/chunks/server.js",
      ".next/static/chunks/client.js",
    ]);
  });

  test("skips JS files with no sourcemap", () => {
    const fs = createMockFs({
      ".next/static/chunks/no-map.js": "console.log('no map')",
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(0);
  });

  test("falls back to .js.map when no sourceMappingURL comment", () => {
    const fs = createMockFs({
      ".next/server/chunks/fallback.js": "server()",
      ".next/server/chunks/fallback.js.map": turbopackMap([
        "turbopack:///[project]/src/api/route.ts",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/api/route.ts"]);
  });

  test("strips __nextjs-internal-proxy.mjs from virtual modules", () => {
    const fs = createMockFs({
      ".next/static/chunks/proxy.js": jsWithMapUrl("proxy()", "proxy.js.map"),
      ".next/static/chunks/proxy.js.map": turbopackMap([
        "turbopack:///[project]/src/components/Card.tsx/__nextjs-internal-proxy.mjs",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/components/Card.tsx"]);
  });

  test("deduplicates source files within a chunk", () => {
    const fs = createMockFs({
      ".next/static/chunks/dup.js": jsWithMapUrl("dup()", "dup.js.map"),
      ".next/static/chunks/dup.js.map": turbopackMap([
        "turbopack:///[project]/src/app.tsx",
        "turbopack:///[project]/src/app.tsx",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/app.tsx"]);
  });

  test("content hash differs for different chunk content", () => {
    const map = turbopackMap(["turbopack:///[project]/src/a.ts"]);
    const fs1 = createMockFs({
      ".next/static/chunks/a.js": jsWithMapUrl("version_1()", "a.js.map"),
      ".next/static/chunks/a.js.map": map,
    });
    const fs2 = createMockFs({
      ".next/static/chunks/a.js": jsWithMapUrl("version_2()", "a.js.map"),
      ".next/static/chunks/a.js.map": map,
    });

    const r1 = scanBuildDir(".next", "/repo", mockFileReader(fs1));
    const r2 = scanBuildDir(".next", "/repo", mockFileReader(fs2));

    expect(r1[0]!.contentHash).not.toEqual(r2[0]!.contentHash);
  });
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/turbopack/src/__tests__/scanner.test.ts`

Expected: FAIL — `scanBuildDir` not found.

- [ ] **Step 3: Write the implementation**

Create `packages/turbopack/src/scanner.ts`:

```ts
/**
 * Sourcemap scanner for Turbopack production builds.
 *
 * Walks a build output directory, finds JS files with sourcemaps,
 * parses the sourcemap `sources[]` arrays, and produces normalized
 * chunk→source entries ready for the soll plugin store.
 */

import { createHash } from "crypto";
import { normalizeTurbopackSource, isUserSource } from "./path-normalize.ts";

/** A chunk→source mapping extracted from a sourcemap. */
export interface ChunkEntry {
  /** Git-root-relative path to the JS chunk file. */
  chunkPath: string;
  /** 8-byte content hash as hex string (16 chars). */
  contentHash: string;
  /** Git-root-relative paths of source files in this chunk. */
  sourceFiles: string[];
}

/** Filesystem abstraction for testability. */
export interface FileReader {
  readFile(path: string): string | null;
  readDir(dir: string): Array<{ name: string; isDirectory: boolean }>;
  exists(path: string): boolean;
}

/**
 * Resolves the sourcemap file path for a JS chunk.
 *
 * Turbopack uses split naming for client chunks: the JS file has a content
 * hash for caching, but `sourceMappingURL` references a `.map` file with
 * a different hash. This function follows the comment first, then falls
 * back to the `.js.map` convention.
 */
function resolveMapFile(jsPath: string, jsContent: string, reader: FileReader): string | null {
  const match = jsContent.match(/\/\/# sourceMappingURL=(.+)$/m);
  if (match) {
    const dir = jsPath.slice(0, jsPath.lastIndexOf("/"));
    const mapPath = dir + "/" + match[1]!.trim();
    if (reader.exists(mapPath)) return mapPath;
  }

  const fallback = jsPath + ".map";
  if (reader.exists(fallback)) return fallback;

  return null;
}

/** Recursively finds all `.js` files under a directory. */
function findJsFiles(dir: string, reader: FileReader): string[] {
  const results: string[] = [];
  for (const entry of reader.readDir(dir)) {
    const fullPath = dir + "/" + entry.name;
    if (entry.isDirectory) {
      results.push(...findJsFiles(fullPath, reader));
    } else if (entry.name.endsWith(".js")) {
      results.push(fullPath);
    }
  }
  return results;
}

/** Parsed sourcemap — only the fields we need. */
interface SourceMap {
  sources?: string[];
  sections?: Array<{ map?: { sources?: string[] } }>;
}

/** Extracts all source paths from a sourcemap (standard or index format). */
function extractSources(mapJson: string): string[] {
  const map: SourceMap = JSON.parse(mapJson);

  if (map.sources && map.sources.length > 0) {
    return map.sources;
  }

  if (map.sections) {
    const sources: string[] = [];
    for (const section of map.sections) {
      if (section.map?.sources) {
        sources.push(...section.map.sources);
      }
    }
    return sources;
  }

  return [];
}

/**
 * Scans a Turbopack build output directory and returns chunk→source entries.
 *
 * @param buildDir  Path to the `.next/` build output directory.
 * @param gitRoot   Absolute path to the git repository root (unused in normalization
 *                  but reserved for future dev-mode absolute path handling).
 * @param reader    Filesystem abstraction (real or mock).
 */
export function scanBuildDir(buildDir: string, gitRoot: string, reader: FileReader): ChunkEntry[] {
  const jsFiles = findJsFiles(buildDir, reader);
  const entries: ChunkEntry[] = [];

  for (const jsPath of jsFiles) {
    const jsContent = reader.readFile(jsPath);
    if (jsContent === null) continue;

    const mapPath = resolveMapFile(jsPath, jsContent, reader);
    if (mapPath === null) continue;

    const mapContent = reader.readFile(mapPath);
    if (mapContent === null) continue;

    const rawSources = extractSources(mapContent);

    const sourceFiles: string[] = [];
    const seen = new Set<string>();
    for (const raw of rawSources) {
      const normalized = normalizeTurbopackSource(raw);
      if (normalized !== null && isUserSource(normalized) && !seen.has(normalized)) {
        seen.add(normalized);
        sourceFiles.push(normalized);
      }
    }

    if (sourceFiles.length === 0) continue;

    const hash = createHash("sha256").update(jsContent).digest();
    const contentHash = Buffer.from(hash.subarray(0, 8)).toString("hex");

    entries.push({ chunkPath: jsPath, contentHash, sourceFiles });
  }

  return entries;
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/turbopack/src/__tests__/scanner.test.ts`

Expected: All 11 tests PASS.

- [ ] **Step 5: Format**

Run: `cd /Users/mario.nebl/Development/personal/soll && bunx oxfmt packages/turbopack/src/scanner.ts packages/turbopack/src/__tests__/scanner.test.ts`

- [ ] **Step 6: Commit**

```bash
git add packages/turbopack/src/scanner.ts packages/turbopack/src/__tests__/scanner.test.ts
git commit -m "feat(turbopack): add sourcemap scanner for production builds"
```

---

### Task 4: Public API and integration

**Files:**
- Create: `packages/turbopack/src/index.ts`

This task wires the scanner to the soll NAPI bindings. The `scanTurbopack()` function creates a `Soll` instance, runs the scanner, and calls `addNode`/`addEdge`/`commit("bundler")`.

No separate test file — the scanner logic is already tested via mock filesystem in Task 3, and the NAPI integration is tested via the Vite plugin pattern (testing the real integration happens during dogfooding on the landing page). The CLI entry point (`cli.mjs`) created in Task 1 calls this function.

- [ ] **Step 1: Write the implementation**

Create `packages/turbopack/src/index.ts`:

```ts
/**
 * @soll/turbopack — Turbopack integration for soll.
 *
 * Scans a Turbopack production build output and writes chunk→source
 * mappings to the soll bundler plugin store. The mappings are consumed
 * by the Playwright fixture via `enable: ["bundler"]` for browser test selection.
 */

import { readFileSync, readdirSync, statSync, existsSync } from "fs";
import { resolve, join } from "path";
import { Soll, getGitRoot } from "-/crates/napi/src/index.ts";
import type { SollInstance } from "-/crates/napi/src/index.ts";
import { scanBuildDir } from "./scanner.ts";
import type { FileReader } from "./scanner.ts";

export type { ChunkEntry } from "./scanner.ts";
export { normalizeTurbopackSource, isUserSource } from "./path-normalize.ts";
export { scanBuildDir } from "./scanner.ts";

/** Options for scanning a Turbopack build. */
export interface ScanTurbopackOptions {
  /** Path to the `.next/` build output directory. */
  buildDir: string;
  /** Git root override (auto-detected if omitted). */
  root?: string;
}

/** Real filesystem adapter for the scanner. */
const osFileReader: FileReader = {
  readFile(path: string): string | null {
    try {
      return readFileSync(path, "utf8");
    } catch {
      return null;
    }
  },
  readDir(dir: string): Array<{ name: string; isDirectory: boolean }> {
    try {
      return readdirSync(dir, { withFileTypes: true }).map((entry) => ({
        name: entry.name,
        isDirectory: entry.isDirectory(),
      }));
    } catch {
      return [];
    }
  },
  exists(path: string): boolean {
    return existsSync(path);
  },
};

/**
 * Scans a Turbopack production build and writes chunk→source mappings
 * to the soll bundler plugin store.
 *
 * Walks `buildDir` for JS files with sourcemaps, extracts `sources[]` arrays,
 * normalizes paths by stripping `turbopack:///[project]/` prefixes, filters
 * framework/runtime/vendor entries, and commits via the plugin-scoped API.
 *
 * @example
 * ```ts
 * import { scanTurbopack } from "@marginallyuseful/soll-turbopack";
 * scanTurbopack({ buildDir: ".next" });
 * ```
 */
export function scanTurbopack(options: ScanTurbopackOptions): void {
  const absBuildDir = resolve(options.buildDir);
  const gitRoot = options.root ?? getGitRoot(absBuildDir);

  const soll: SollInstance = new Soll({
    root: gitRoot,
    include: [],
    enable: ["bundler"],
  });

  const entries = scanBuildDir(absBuildDir, gitRoot, osFileReader);

  if (entries.length === 0) {
    console.warn("[soll-turbopack] no chunks with user sources found — is productionBrowserSourceMaps enabled?");
    return;
  }

  for (const entry of entries) {
    soll.addNode(entry.chunkPath, {
      plugin: "bundler",
      annotations: { type: "chunk", contentHash: entry.contentHash },
    });

    for (const sourcePath of entry.sourceFiles) {
      soll.addEdge(entry.chunkPath, sourcePath, { plugin: "bundler" });
    }
  }

  soll.commit("bundler");

  console.log(`[soll-turbopack] committed ${entries.length} chunks to bundler plugin store`);
}
```

- [ ] **Step 2: Typecheck**

Run: `cd /Users/mario.nebl/Development/personal/soll && cd packages/turbopack && bunx tsc --noEmit`

Expected: No errors.

- [ ] **Step 3: Build**

Run: `cd /Users/mario.nebl/Development/personal/soll && cd packages/turbopack && bun run build`

Expected: `dist/` created with `.js`, `.cjs`, `.d.ts`, `.d.cts` files for all three source files.

- [ ] **Step 4: Format**

Run: `cd /Users/mario.nebl/Development/personal/soll && bunx oxfmt packages/turbopack/src/index.ts`

- [ ] **Step 5: Commit**

```bash
git add packages/turbopack/src/index.ts
git commit -m "feat(turbopack): add scanTurbopack() public API"
```

---

### Task 5: Verify all tests and build

**Files:** None (verification only).

- [ ] **Step 1: Run all turbopack tests**

Run: `cd /Users/mario.nebl/Development/personal/soll && bun test packages/turbopack/`

Expected: All tests pass (8 path-normalize + 11 scanner = 19 total).

- [ ] **Step 2: Run full workspace verification**

Run: `cd /Users/mario.nebl/Development/personal/soll && cargo xtask verify`

Expected: All existing tests still pass, no clippy warnings, no format issues. The new package builds, typechecks, and tests pass alongside all existing packages.

- [ ] **Step 3: Commit any fixups if needed**

If verification reveals issues, fix and commit with:

```bash
git commit -m "fix(turbopack): resolve verification issues"
```
