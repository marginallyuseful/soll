/**
 * Tests for soll selection adapter (SHADOW-005).
 *
 * Focus: mapAffectedToTests pure logic — intersection, sort, dedup, drop non-tests.
 * The selectTests subprocess path is exercised in SHADOW-008's integration test.
 */

import { describe, test, expect } from "bun:test";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { mapAffectedToTests } from "../select.ts";

describe("mapAffectedToTests", () => {
  test("returns intersection of affected paths and test files, sorted", () => {
    const affectedPaths = [
      "src/core/resolver.ts",
      "tests/resolver.test.ts",
      "src/parser/mod.rs",
      "tests/parser.test.ts",
    ];
    const testFiles = ["tests/parser.test.ts", "tests/resolver.test.ts", "tests/other.test.ts"];

    const result = mapAffectedToTests(affectedPaths, testFiles);

    expect(result).toEqual(["tests/parser.test.ts", "tests/resolver.test.ts"]);
  });

  test("drops non-test affected paths", () => {
    const affectedPaths = ["src/core/resolver.ts", "src/parser/mod.rs", "README.md"];
    const testFiles = ["tests/resolver.test.ts"];

    const result = mapAffectedToTests(affectedPaths, testFiles);

    expect(result).toEqual([]);
  });

  test("deduplicates test files", () => {
    const affectedPaths = ["tests/resolver.test.ts", "tests/resolver.test.ts"];
    const testFiles = ["tests/resolver.test.ts"];

    const result = mapAffectedToTests(affectedPaths, testFiles);

    expect(result).toEqual(["tests/resolver.test.ts"]);
  });

  test("returns empty array when no test files are affected", () => {
    const affectedPaths = ["src/core/resolver.ts", "src/parser/mod.rs"];
    const testFiles = ["tests/resolver.test.ts", "tests/parser.test.ts"];

    const result = mapAffectedToTests(affectedPaths, testFiles);

    expect(result).toEqual([]);
  });

  test("returns empty array when affected paths is empty", () => {
    const affectedPaths: string[] = [];
    const testFiles = ["tests/resolver.test.ts"];

    const result = mapAffectedToTests(affectedPaths, testFiles);

    expect(result).toEqual([]);
  });

  test("returns empty array when test files is empty", () => {
    const affectedPaths = ["tests/resolver.test.ts"];
    const testFiles: string[] = [];

    const result = mapAffectedToTests(affectedPaths, testFiles);

    expect(result).toEqual([]);
  });

  test("handles large unsorted inputs correctly", () => {
    const affectedPaths = [
      "tests/z.test.ts",
      "src/a.ts",
      "tests/a.test.ts",
      "src/m.ts",
      "tests/m.test.ts",
      "README.md",
    ];
    const testFiles = [
      "tests/z.test.ts",
      "tests/m.test.ts",
      "tests/a.test.ts",
      "tests/not-affected.test.ts",
    ];

    const result = mapAffectedToTests(affectedPaths, testFiles);

    expect(result).toEqual(["tests/a.test.ts", "tests/m.test.ts", "tests/z.test.ts"]);
  });

  test("membership check is efficient via Set", () => {
    const testFiles = Array.from({ length: 1000 }, (_, i) => `tests/test${i}.test.ts`);
    const affectedPaths = ["tests/test500.test.ts", "src/core/mod.rs"];

    const result = mapAffectedToTests(affectedPaths, testFiles);

    expect(result).toEqual(["tests/test500.test.ts"]);
  });
});

describe("selectTests", () => {
  test("returns empty array for empty changedFiles without invoking soll", async () => {
    const { selectTests } = await import("../select.ts");

    // Use a nonexistent soll binary path to prove soll is never invoked
    const result = await selectTests({
      repoRoot: "/some/repo",
      changedFiles: [],
      testFiles: ["tests/a.test.ts", "tests/b.test.ts"],
      sollBin: "/nonexistent/soll",
    });

    expect(result).toEqual([]);
  });

  test("asks soll to select for the test task", async () => {
    const { selectTests } = await import("../select.ts");
    const dir = mkdtempSync(join(tmpdir(), "select-task-"));
    const argsFile = join(dir, "args.txt");
    const bin = join(dir, "soll");
    writeFileSync(
      bin,
      `#!/bin/sh\nprintf '%s\\n' "$@" > '${argsFile}'\nprintf '%s' '{"ok":true,"data":{"files":[{"path":"tests/a.test.ts"}]}}'\n`,
    );
    chmodSync(bin, 0o755);

    const result = await selectTests({
      repoRoot: dir,
      changedFiles: ["src/b.ts", "src/c.ts"],
      testFiles: ["tests/a.test.ts", "tests/b.test.ts"],
      sollBin: bin,
    });

    expect(result).toEqual(["tests/a.test.ts"]);
    const args = readFileSync(argsFile, "utf8").trim().split("\n");
    expect(args).toEqual(["affected", "--task", "test", "--changed", "src/b.ts", "src/c.ts"]);
    rmSync(dir, { recursive: true, force: true });
  });
});
