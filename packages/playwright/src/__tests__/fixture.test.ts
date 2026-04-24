/**
 * Tests for the soll Playwright fixture selection and recording logic.
 *
 * Tests `sollPageFixture` with mocked NAPI bindings and Playwright types.
 * Selection is tested via the annotations added to TestInfo.
 */

import { describe, test, expect, mock, beforeEach } from "bun:test";

// State captured from mocks.
let constructorArgs: { enable?: string[] } | undefined;
let affectedPaths: string[] = [];
let addedEdges: Array<{ from: string; to: string }> = [];
let committed: string[] = [];
let graphFiles: string[] = [];
let changedFilesOverride: string[] = [];

// Mock the NAPI bindings.
mock.module("-/crates/napi/src/index.ts", () => ({
  Soll: class {
    constructor(opts: { enable?: string[] }) {
      constructorArgs = opts;
    }
    getAffectedFiles() {
      return {
        affectedFiles: affectedPaths.map((p) => ({ path: p })),
        diagnostics: [],
      };
    }
    getFiles() {
      return graphFiles;
    }
    addEdge(from: string, to: string) {
      addedEdges.push({ from, to });
    }
    commit(name: string) {
      committed.push(name);
    }
  },
  getGitRoot: () => "/repo",
  getChangedFiles: () => changedFilesOverride,
}));

const { sollPageFixture } = await import("../fixture.ts");

/** Creates a minimal mock Page with event emitter. */
function mockPage(): any {
  const listeners: Record<string, Array<(arg: any) => void>> = {};
  return {
    on(event: string, fn: (arg: any) => void) {
      (listeners[event] ??= []).push(fn);
    },
    _emit(event: string, arg: any) {
      for (const fn of listeners[event] ?? []) fn(arg);
    },
  };
}

/** Creates a minimal mock BrowserContext. */
function mockContext(): any {
  return {
    on(_event: string, _fn: (arg: any) => void) {},
  };
}

/** Creates a minimal mock TestInfo. */
function mockTestInfo(file = "/repo/e2e/checkout.spec.ts"): any {
  return {
    file,
    project: { name: "chromium" },
    annotations: [] as Array<{ type: string; description: string }>,
    skip(_condition: boolean, _reason: string) {},
  };
}

describe("sollPageFixture selection", () => {
  beforeEach(() => {
    constructorArgs = undefined;
    affectedPaths = [];
    addedEdges = [];
    committed = [];
    graphFiles = [];
    changedFilesOverride = [];
  });

  test("enables bundler and browser-test provisions", async () => {
    await sollPageFixture(mockPage(), mockContext(), async () => {}, mockTestInfo(), {});
    expect(constructorArgs?.enable).toEqual(["bundler", "browser-test"]);
  });

  test("skips test when no files changed", async () => {
    const info = mockTestInfo();
    await sollPageFixture(mockPage(), mockContext(), async () => {}, info, {});
    expect(info.annotations).toContainEqual(
      expect.objectContaining({ description: expect.stringContaining("no changed files") }),
    );
  });

  test("selects test when file changed directly", async () => {
    changedFilesOverride = ["e2e/checkout.spec.ts"];
    const info = mockTestInfo();
    await sollPageFixture(mockPage(), mockContext(), async () => {}, info, {});
    expect(info.annotations).toContainEqual(
      expect.objectContaining({ description: expect.stringContaining("changed directly") }),
    );
  });

  test("selects test when in affected set via chunk", async () => {
    changedFilesOverride = ["src/cart.ts"];
    affectedPaths = ["e2e/checkout.spec.ts", "dist/assets/checkout.js"];
    const info = mockTestInfo();
    await sollPageFixture(mockPage(), mockContext(), async () => {}, info, {});
    expect(info.annotations).toContainEqual(
      expect.objectContaining({
        description: expect.stringContaining("affected via import graph"),
      }),
    );
  });

  test("skips test when not in affected set", async () => {
    changedFilesOverride = ["src/unrelated.ts"];
    affectedPaths = ["src/other.ts"];
    const info = mockTestInfo();
    await sollPageFixture(mockPage(), mockContext(), async () => {}, info, {});
    expect(info.annotations).toContainEqual(
      expect.objectContaining({ description: expect.stringContaining("not in affected set") }),
    );
  });

  test("selects test matching alwaysRun pattern", async () => {
    const info = mockTestInfo();
    await sollPageFixture(mockPage(), mockContext(), async () => {}, info, {
      alwaysRun: ["checkout"],
    });
    expect(info.annotations).toContainEqual(
      expect.objectContaining({ description: expect.stringContaining("alwaysRun") }),
    );
  });
});

describe("sollPageFixture recording", () => {
  beforeEach(() => {
    constructorArgs = undefined;
    affectedPaths = [];
    addedEdges = [];
    committed = [];
    graphFiles = [];
    changedFilesOverride = [];
  });

  test("commits browser-test edges after test run", async () => {
    changedFilesOverride = ["src/cart.ts"];
    affectedPaths = ["e2e/checkout.spec.ts"];
    graphFiles = ["dist/assets/checkout-a1b2.js"];

    const page = mockPage();
    const info = mockTestInfo();

    await sollPageFixture(
      page,
      mockContext(),
      async (p) => {
        p._emit("response", { url: () => "http://localhost:3000/assets/checkout-a1b2.js" });
      },
      info,
      {},
    );

    expect(addedEdges).toContainEqual({
      from: "e2e/checkout.spec.ts",
      to: "dist/assets/checkout-a1b2.js",
    });
    expect(committed).toContain("browser-test");
  });
});
