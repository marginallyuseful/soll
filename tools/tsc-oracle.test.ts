/**
 * Tests for tsc-oracle using a small inline fixture.
 */

import { assertEquals, assertArrayIncludes } from "jsr:@std/assert";
import * as path from "jsr:@std/path";
import { collectTsFiles, buildGraph, extractImports, parseArgs } from "./tsc-oracle.ts";
import ts from "npm:typescript@5";

// ---------------------------------------------------------------------------
// Fixture helpers
// ---------------------------------------------------------------------------

/** Creates a temporary directory with the given file tree and returns the root path. */
function createFixture(files: Record<string, string>): string {
  const root = Deno.makeTempDirSync({ prefix: "tsc-oracle-test-" });
  for (const [rel, content] of Object.entries(files)) {
    const abs = path.join(root, rel);
    Deno.mkdirSync(path.dirname(abs), { recursive: true });
    Deno.writeTextFileSync(abs, content);
  }
  return root;
}

function cleanupFixture(root: string) {
  try {
    Deno.removeSync(root, { recursive: true });
  } catch {
    // best-effort cleanup
  }
}

// ---------------------------------------------------------------------------
// parseArgs
// ---------------------------------------------------------------------------

Deno.test("parseArgs parses --root, --changed, and --exclude-prefix", () => {
  const result = parseArgs(["--root", "/tmp/repo", "--changed", "src/a.ts", "--exclude-prefix", "vendor/"]);
  assertEquals(result.changed, "src/a.ts");
  assertEquals(result.excludePrefixes, ["vendor/"]);
  // root is resolved to absolute
  assertEquals(path.isAbsolute(result.root), true);
});

// ---------------------------------------------------------------------------
// collectTsFiles
// ---------------------------------------------------------------------------

Deno.test("collectTsFiles finds .ts files and excludes .d.ts, node_modules, dist", () => {
  const root = createFixture({
    "src/a.ts": "",
    "src/b.d.ts": "",
    "src/c.tsx": "",
    "node_modules/pkg/index.ts": "",
    "dist/output.ts": "",
    ".git/objects/file.ts": "",
    "vendor/gen.ts": "",
  });

  try {
    const files = collectTsFiles(root, []);
    assertEquals(files, ["src/a.ts", "vendor/gen.ts"]);

    const filesExcluded = collectTsFiles(root, ["vendor/"]);
    assertEquals(filesExcluded, ["src/a.ts"]);
  } finally {
    cleanupFixture(root);
  }
});

// ---------------------------------------------------------------------------
// extractImports
// ---------------------------------------------------------------------------

Deno.test("extractImports finds static imports, re-exports, and dynamic imports", () => {
  const code = `
    import { foo } from "./foo";
    import type { Bar } from "./bar";
    export { baz } from "./baz";
    const mod = import("./dynamic");
  `;
  const sourceFile = ts.createSourceFile("test.ts", code, ts.ScriptTarget.Latest, true);
  const specifiers = extractImports(sourceFile);
  assertEquals(specifiers, ["./foo", "./bar", "./baz", "./dynamic"]);
});

// ---------------------------------------------------------------------------
// buildGraph — small fixture
// ---------------------------------------------------------------------------

Deno.test("buildGraph builds edges and computes affected set", () => {
  const root = createFixture({
    "a.ts": `import { b } from "./b";\nexport const a = b;`,
    "b.ts": `import { c } from "./c";\nexport const b = c;`,
    "c.ts": `export const c = 1;`,
    "d.ts": `export const d = 2;`, // disconnected
  });

  try {
    const files = collectTsFiles(root, []);
    assertEquals(files.length, 4);

    const output = buildGraph(root, files, "c.ts");

    // a.ts → b.ts, b.ts → c.ts
    assertEquals(output.edges["a.ts"], ["b.ts"]);
    assertEquals(output.edges["b.ts"], ["c.ts"]);
    assertEquals(output.edges["c.ts"], []);
    assertEquals(output.edges["d.ts"], []);

    // affected(c.ts) = { c.ts, b.ts, a.ts } via reverse BFS
    assertEquals(output.affected.length, 3);
    assertArrayIncludes(output.affected, ["a.ts", "b.ts", "c.ts"]);

    // d.ts is not affected
    assertEquals(output.affected.includes("d.ts"), false);
  } finally {
    cleanupFixture(root);
  }
});

Deno.test("buildGraph handles missing changed file gracefully", () => {
  const root = createFixture({
    "a.ts": `export const a = 1;`,
  });

  try {
    const files = collectTsFiles(root, []);
    const output = buildGraph(root, files, "nonexistent.ts");
    assertEquals(output.affected, []);
  } finally {
    cleanupFixture(root);
  }
});

Deno.test("buildGraph excludes self-edges", () => {
  // A file that somehow imports itself should not create a self-edge.
  const root = createFixture({
    "a.ts": `import { x } from "./a";\nexport const x = 1;`,
  });

  try {
    const files = collectTsFiles(root, []);
    const output = buildGraph(root, files, "a.ts");
    assertEquals(output.edges["a.ts"], []);
    assertEquals(output.affected, ["a.ts"]);
  } finally {
    cleanupFixture(root);
  }
});
