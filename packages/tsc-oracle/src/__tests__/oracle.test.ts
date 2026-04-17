/**
 * Tests for tsc-oracle using small inline fixtures.
 */

import { test, expect } from "bun:test";
import * as fs from "fs";
import * as path from "path";
import ts from "typescript";
import {
  parseArgs,
  collectTsFiles,
  extractImports,
  buildGraph,
  buildWorkspacePackageMap,
  findSourceEntry,
  createTempFixture,
} from "-/packages/tsc-oracle/src/index.ts";

function cleanupFixture(root: string) {
  try {
    fs.rmSync(root, { recursive: true, force: true });
  } catch {
    // best-effort cleanup
  }
}

// ---------------------------------------------------------------------------
// parseArgs
// ---------------------------------------------------------------------------

test("parseArgs parses --root, --changed, and --exclude-prefix", () => {
  const result = parseArgs(["--root", "/tmp/repo", "--changed", "src/a.ts", "--exclude-prefix", "vendor/"]);
  expect(result.changed).toBe("src/a.ts");
  expect(result.excludePrefixes).toEqual(["vendor/"]);
  expect(path.isAbsolute(result.root)).toBe(true);
});

// ---------------------------------------------------------------------------
// collectTsFiles
// ---------------------------------------------------------------------------

test("collectTsFiles finds .ts and .tsx files and excludes .d.ts, node_modules, dist", () => {
  const root = createTempFixture({
    "src/a.ts": "",
    "src/b.d.ts": "",
    "src/c.tsx": "",
    "src/d.d.tsx": "",
    "node_modules/pkg/index.ts": "",
    "dist/output.ts": "",
    ".git/objects/file.ts": "",
    "vendor/gen.ts": "",
  });

  try {
    const files = collectTsFiles(root, []);
    expect(files).toEqual(["src/a.ts", "src/c.tsx", "vendor/gen.ts"]);

    const filesExcluded = collectTsFiles(root, ["vendor/"]);
    expect(filesExcluded).toEqual(["src/a.ts", "src/c.tsx"]);
  } finally {
    cleanupFixture(root);
  }
});

// ---------------------------------------------------------------------------
// extractImports
// ---------------------------------------------------------------------------

test("extractImports finds static imports, re-exports, and dynamic imports", () => {
  const code = `
    import { foo } from "./foo";
    import type { Bar } from "./bar";
    export { baz } from "./baz";
    const mod = import("./dynamic");
  `;
  const sourceFile = ts.createSourceFile("test.ts", code, ts.ScriptTarget.Latest, true);
  const specifiers = extractImports(sourceFile);
  expect(specifiers).toEqual(["./foo", "./bar", "./baz", "./dynamic"]);
});

// ---------------------------------------------------------------------------
// buildGraph — small fixtures
// ---------------------------------------------------------------------------

test("buildGraph builds edges and computes affected set", () => {
  const root = createTempFixture({
    "a.ts": `import { b } from "./b";\nexport const a = b;`,
    "b.ts": `import { c } from "./c";\nexport const b = c;`,
    "c.ts": `export const c = 1;`,
    "d.ts": `export const d = 2;`,
  });

  try {
    const files = collectTsFiles(root, []);
    expect(files.length).toBe(4);

    const output = buildGraph(root, files, "c.ts");

    expect(output.edges["a.ts"]).toEqual(["b.ts"]);
    expect(output.edges["b.ts"]).toEqual(["c.ts"]);
    expect(output.edges["c.ts"]).toEqual([]);
    expect(output.edges["d.ts"]).toEqual([]);

    expect(output.affected.length).toBe(3);
    expect(output.affected).toEqual(expect.arrayContaining(["a.ts", "b.ts", "c.ts"]));
    expect(output.affected.includes("d.ts")).toBe(false);
  } finally {
    cleanupFixture(root);
  }
});

test("buildGraph resolves edges from .tsx files", () => {
  const root = createTempFixture({
    "src/Button.tsx": `import { helper } from "./helper";\nexport const Button = () => null;`,
    "src/helper.ts": `export const helper = "x";`,
  });

  try {
    const files = collectTsFiles(root, []);
    expect(files).toEqual(["src/Button.tsx", "src/helper.ts"]);

    const output = buildGraph(root, files, "src/helper.ts");
    expect(output.edges["src/Button.tsx"]).toEqual(["src/helper.ts"]);
    expect(output.edges["src/helper.ts"]).toEqual([]);
    expect(output.affected).toEqual(expect.arrayContaining(["src/Button.tsx", "src/helper.ts"]));
  } finally {
    cleanupFixture(root);
  }
});

test("buildGraph handles missing changed file gracefully", () => {
  const root = createTempFixture({
    "a.ts": `export const a = 1;`,
  });

  try {
    const files = collectTsFiles(root, []);
    const output = buildGraph(root, files, "nonexistent.ts");
    expect(output.affected).toEqual([]);
  } finally {
    cleanupFixture(root);
  }
});

// ---------------------------------------------------------------------------
// buildWorkspacePackageMap
// ---------------------------------------------------------------------------

test("buildWorkspacePackageMap finds packages with exports['.'] source entry", () => {
  const root = createTempFixture({
    "packages/a/package.json": JSON.stringify({
      name: "@test/a",
      exports: { ".": "./src/index.ts" },
    }),
    "packages/a/src/index.ts": "export const a = 1;",
  });

  try {
    const map = buildWorkspacePackageMap(root);
    const pkg = map.get("@test/a");
    expect(pkg).toBeDefined();
    expect(pkg!.sourceEntry).toBe(path.join(root, "packages/a/src/index.ts"));
  } finally {
    cleanupFixture(root);
  }
});

test("buildWorkspacePackageMap finds packages with main pointing to .ts", () => {
  const root = createTempFixture({
    "packages/b/package.json": JSON.stringify({ name: "@test/b", main: "./src/index.ts" }),
    "packages/b/src/index.ts": "export const b = 2;",
  });

  try {
    const map = buildWorkspacePackageMap(root);
    const pkg = map.get("@test/b");
    expect(pkg?.sourceEntry).toBe(path.join(root, "packages/b/src/index.ts"));
  } finally {
    cleanupFixture(root);
  }
});

test("buildWorkspacePackageMap probes src/index.ts when no explicit entry", () => {
  const root = createTempFixture({
    "packages/c/package.json": JSON.stringify({ name: "@test/c" }),
    "packages/c/src/index.ts": "export const c = 3;",
  });

  try {
    const map = buildWorkspacePackageMap(root);
    const pkg = map.get("@test/c");
    expect(pkg?.sourceEntry).toBe(path.join(root, "packages/c/src/index.ts"));
  } finally {
    cleanupFixture(root);
  }
});

test("buildWorkspacePackageMap does not descend into node_modules or dist", () => {
  const root = createTempFixture({
    "node_modules/@external/pkg/package.json": JSON.stringify({ name: "@external/pkg" }),
    "node_modules/@external/pkg/index.ts": "export const x = 1;",
    "dist/some/package.json": JSON.stringify({ name: "dist-pkg" }),
  });

  try {
    const map = buildWorkspacePackageMap(root);
    expect(map.has("@external/pkg")).toBe(false);
    expect(map.has("dist-pkg")).toBe(false);
  } finally {
    cleanupFixture(root);
  }
});

test("findSourceEntry prefers exports['.'] over main", () => {
  const root = createTempFixture({
    "src/index.ts": "export const x = 1;",
    "src/other.ts": "export const y = 2;",
  });

  try {
    const entry = findSourceEntry(root, {
      name: "pkg",
      exports: { ".": "./src/index.ts" },
      main: "./src/other.ts",
    });
    expect(entry).toBe(path.join(root, "src/index.ts"));
  } finally {
    cleanupFixture(root);
  }
});

// ---------------------------------------------------------------------------
// buildGraph — workspace cross-package resolution
// ---------------------------------------------------------------------------

test("buildGraph resolves bare workspace package imports to source entry", () => {
  const root = createTempFixture({
    "packages/ui/package.json": JSON.stringify({ name: "@test/ui", main: "./src/index.ts" }),
    "packages/ui/src/index.ts": "export const ui = 1;",
    "packages/app/package.json": JSON.stringify({ name: "@test/app" }),
    "packages/app/src/main.ts": `import { ui } from "@test/ui";\nexport const app = ui;`,
  });

  try {
    const files = collectTsFiles(root, []);
    const output = buildGraph(root, files, "packages/ui/src/index.ts");

    expect(output.edges["packages/app/src/main.ts"]).toContain(
      "packages/ui/src/index.ts"
    );
    expect(output.affected).toContain("packages/app/src/main.ts");
  } finally {
    cleanupFixture(root);
  }
});

test("buildGraph resolves wildcard exports subpath workspace imports", () => {
  const root = createTempFixture({
    "packages/lib/package.json": JSON.stringify({
      name: "@test/lib",
      exports: { ".": "./src/index.ts", "./*": "./src/*.ts" },
    }),
    "packages/lib/src/index.ts": "export const x = 1;",
    "packages/lib/src/utils.ts": "export const utils = () => {};",
    "packages/app/src/main.ts": `import { utils } from "@test/lib/utils";\nexport const app = utils;`,
  });

  try {
    const files = collectTsFiles(root, []);
    const output = buildGraph(root, files, "packages/lib/src/utils.ts");

    expect(output.edges["packages/app/src/main.ts"]).toContain(
      "packages/lib/src/utils.ts"
    );
    expect(output.affected).toContain("packages/app/src/main.ts");
  } finally {
    cleanupFixture(root);
  }
});

test("buildGraph resolves .js extension imports to .ts source files (NodeNext ESM style)", () => {
  const root = createTempFixture({
    "packages/a/src/main.ts": `import { util } from "./util.js";\nexport const x = util;`,
    "packages/a/src/util.ts": `export const util = 1;`,
  });

  try {
    const files = collectTsFiles(root, []);
    const output = buildGraph(root, files, "packages/a/src/util.ts");

    expect(output.edges["packages/a/src/main.ts"]).toContain("packages/a/src/util.ts");
    expect(output.affected).toContain("packages/a/src/main.ts");
  } finally {
    cleanupFixture(root);
  }
});

test("buildGraph resolves workspace imports with exports['.'] pointing directly to .ts", () => {
  const root = createTempFixture({
    "packages/schema/package.json": JSON.stringify({
      name: "@test/schema",
      exports: { ".": "./src/index.ts", "./*": "./src/*.ts" },
    }),
    "packages/schema/src/index.ts": "export const Schema = {};",
    "packages/consumer/src/a.ts": `import { Schema } from "@test/schema";\nexport const x = Schema;`,
  });

  try {
    const files = collectTsFiles(root, []);
    const output = buildGraph(root, files, "packages/schema/src/index.ts");

    expect(output.edges["packages/consumer/src/a.ts"]).toContain(
      "packages/schema/src/index.ts"
    );
    expect(output.affected).toContain("packages/consumer/src/a.ts");
  } finally {
    cleanupFixture(root);
  }
});

test("buildGraph excludes self-edges", () => {
  const root = createTempFixture({
    "a.ts": `import { x } from "./a";\nexport const x = 1;`,
  });

  try {
    const files = collectTsFiles(root, []);
    const output = buildGraph(root, files, "a.ts");
    expect(output.edges["a.ts"]).toEqual([]);
    expect(output.affected).toEqual(["a.ts"]);
  } finally {
    cleanupFixture(root);
  }
});
