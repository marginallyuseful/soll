/**
 * Tests for tsc-oracle using small inline fixtures.
 */

import * as fs from "fs";
import * as path from "path";
import ts from "typescript";
import {
  parseArgs,
  collectTsFiles,
  extractImports,
  buildGraph,
  createTempFixture,
} from "../index";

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
