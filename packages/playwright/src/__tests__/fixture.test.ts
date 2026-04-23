/**
 * Tests for the soll Playwright fixture selection logic.
 *
 * Tests `computeSelection` which determines whether a test should
 * run based on changed files and the import graph. After `soll.enable()`,
 * the graph has test→chunk→source edges, so selection just checks
 * whether the test file appears in the affected set.
 */

import { describe, test, expect, mock } from "bun:test";

// Mock the NAPI bindings before importing the fixture module.
mock.module("-/crates/napi/src/index.ts", () => ({
  Soll: class {},
  getGitRoot: () => "/repo",
  getChangedFiles: () => [],
}));

const { computeSelection } = await import("../fixture.ts");
type SelectionInput = Parameters<typeof computeSelection>[0];

/** Creates a mock SollInstance that returns the given affected paths. */
function mockScope(affectedPaths: string[] = []): SelectionInput["scope"] {
  return {
    getAffectedFiles: () => ({
      affectedFiles: affectedPaths.map((p) => ({ path: p })),
      diagnostics: [],
    }),
  } as any;
}

/** Builds a SelectionInput with defaults. */
function input(overrides: Partial<SelectionInput> = {}): SelectionInput {
  return {
    scope: mockScope(),
    testFile: "e2e/checkout.spec.ts",
    changedFiles: ["src/cart.ts"],
    config: {},
    ...overrides,
  };
}

describe("computeSelection", () => {
  test("selects test when test file changed directly", () => {
    const result = computeSelection(input({ changedFiles: ["e2e/checkout.spec.ts"] }));
    expect(result.selected).toBe(true);
    expect(result.reason).toContain("test file changed directly");
  });

  test("skips test when no files changed", () => {
    const result = computeSelection(input({ changedFiles: [] }));
    expect(result.selected).toBe(false);
    expect(result.reason).toContain("no changed files");
  });

  test("selects test matching alwaysRun pattern", () => {
    const result = computeSelection(
      input({
        changedFiles: [],
        config: { alwaysRun: ["checkout"] },
      }),
    );
    expect(result.selected).toBe(true);
    expect(result.reason).toContain("alwaysRun");
  });

  test("selects test when it appears in affected set (via chunk)", () => {
    // After soll.enable(), test→chunk→source edges are in the graph.
    // When a source changes, the test appears in the affected set.
    const scope = mockScope(["e2e/checkout.spec.ts", "dist/assets/checkout.js"]);
    const result = computeSelection(input({ scope }));
    expect(result.selected).toBe(true);
    expect(result.reason).toContain("affected via import graph");
  });

  test("skips test not in affected set", () => {
    // Test is not affected by the changed file.
    const scope = mockScope(["src/other.ts"]);
    const result = computeSelection(input({ scope, changedFiles: ["src/unrelated.ts"] }));
    expect(result.selected).toBe(false);
    expect(result.reason).toContain("not in affected set");
  });

  test("selects test affected via static import graph (page objects)", () => {
    // Test imports a page object that transitively imports the changed file.
    const scope = mockScope(["e2e/checkout.spec.ts", "e2e/helpers/auth.ts"]);
    const result = computeSelection(input({ scope, changedFiles: ["e2e/helpers/auth.ts"] }));
    expect(result.selected).toBe(true);
    expect(result.reason).toContain("affected via import graph");
  });

  test("selects test when multiple chunks are affected", () => {
    const scope = mockScope([
      "e2e/checkout.spec.ts",
      "dist/assets/checkout.js",
      "dist/assets/cart.js",
    ]);
    const result = computeSelection(input({ scope }));
    expect(result.selected).toBe(true);
  });

  test("skips when changed file only affects unrelated tests", () => {
    // Another test is affected, but not this one.
    const scope = mockScope(["e2e/other.spec.ts"]);
    const result = computeSelection(input({ scope, changedFiles: ["src/other.ts"] }));
    expect(result.selected).toBe(false);
  });
});
