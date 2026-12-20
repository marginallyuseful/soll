/**
 * Tests for the soll Playwright fixture selection and recording logic.
 *
 * Tests `sollPageFixture` with mocked NAPI bindings and Playwright types.
 * Selection is tested via the annotations added to TestInfo.
 */

import type { Page, BrowserContext, TestInfo } from "@playwright/test";
import { describe, test, expect, mock, beforeEach } from "bun:test";

// State captured from mocks.
let constructorArgs: { enable?: string[] } | undefined;
let affectedPaths: string[] = [];
let addedEdges: Array<{ from: string; to: string }> = [];
let committed: string[] = [];
let graphFiles: string[] = [];
let changedFilesOverride: string[] = [];
let affectedCalls: Array<{ changedFiles: string[]; options: { task?: string } | undefined }> = [];

// Mock the NAPI bindings.
mock.module("-/crates/napi/src/index.ts", () => ({
  Soll: class {
    constructor(opts: { enable?: string[] }) {
      constructorArgs = opts;
    }
    getAffectedFiles(changedFiles: string[], options?: { task?: string }) {
      affectedCalls.push({ changedFiles, options });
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

const { sollPageFixture } = await import("-/packages/playwright/src/fixture.ts");

/** A mock Page that exposes `_emit` for simulating browser events. */
interface MockPage extends Pick<Page, "on"> {
  _emit(event: string, arg: unknown): void;
}

/** Creates a mock Page with event emitter support. */
function mockPage(): MockPage {
  const listeners: Record<string, Array<(arg: unknown) => void>> = {};
  return {
    on(event: string, fn: (...args: never[]) => void) {
      (listeners[event] ??= []).push(fn as (arg: unknown) => void);
      return this as unknown as Page;
    },
    _emit(event: string, arg: unknown) {
      for (const fn of listeners[event] ?? []) fn(arg);
    },
  };
}

/** Creates a minimal mock BrowserContext. */
function mockContext(): Pick<BrowserContext, "on"> {
  return {
    on(_event: string, _fn: (arg: never) => void) {
      return this as unknown as BrowserContext;
    },
  };
}

/** Creates a minimal mock TestInfo. */
function mockTestInfo(
  file = "/repo/e2e/checkout.spec.ts",
): Pick<TestInfo, "file" | "project" | "annotations"> & { skip: TestInfo["skip"] } {
  return {
    file,
    project: { name: "chromium" } as TestInfo["project"],
    annotations: [] as TestInfo["annotations"],
    skip(_conditionOrUndefined?: boolean, _description?: string) {},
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
    affectedCalls = [];
  });

  test("enables bundler and browser-test provisions", async () => {
    const info = mockTestInfo();
    await sollPageFixture(
      mockPage() as unknown as Page,
      mockContext() as unknown as BrowserContext,
      async () => {},
      info as unknown as TestInfo,
      {},
    );
    expect(constructorArgs?.enable).toEqual(["bundler", "browser-test"]);
  });

  test("skips test when no files changed", async () => {
    const info = mockTestInfo();
    await sollPageFixture(
      mockPage() as unknown as Page,
      mockContext() as unknown as BrowserContext,
      async () => {},
      info as unknown as TestInfo,
      {},
    );
    expect(info.annotations).toContainEqual(
      expect.objectContaining({ description: expect.stringContaining("no changed files") }),
    );
  });

  test("selects test when file changed directly", async () => {
    changedFilesOverride = ["e2e/checkout.spec.ts"];
    const info = mockTestInfo();
    await sollPageFixture(
      mockPage() as unknown as Page,
      mockContext() as unknown as BrowserContext,
      async () => {},
      info as unknown as TestInfo,
      {},
    );
    expect(info.annotations).toContainEqual(
      expect.objectContaining({ description: expect.stringContaining("changed directly") }),
    );
  });

  test("selects test when in affected set via chunk", async () => {
    changedFilesOverride = ["src/cart.ts"];
    affectedPaths = ["e2e/checkout.spec.ts", "dist/assets/checkout.js"];
    const info = mockTestInfo();
    await sollPageFixture(
      mockPage() as unknown as Page,
      mockContext() as unknown as BrowserContext,
      async () => {},
      info as unknown as TestInfo,
      {},
    );
    expect(info.annotations).toContainEqual(
      expect.objectContaining({
        description: expect.stringContaining("affected via import graph"),
      }),
    );
  });

  test("selects with the test task", async () => {
    changedFilesOverride = ["src/cart.ts"];
    const info = mockTestInfo();
    await sollPageFixture(
      mockPage() as unknown as Page,
      mockContext() as unknown as BrowserContext,
      async () => {},
      info as unknown as TestInfo,
      {},
    );
    expect(affectedCalls).toEqual([{ changedFiles: ["src/cart.ts"], options: { task: "test" } }]);
  });

  test("skips test when not in affected set", async () => {
    changedFilesOverride = ["src/unrelated.ts"];
    affectedPaths = ["src/other.ts"];
    const info = mockTestInfo();
    await sollPageFixture(
      mockPage() as unknown as Page,
      mockContext() as unknown as BrowserContext,
      async () => {},
      info as unknown as TestInfo,
      {},
    );
    expect(info.annotations).toContainEqual(
      expect.objectContaining({ description: expect.stringContaining("not in affected set") }),
    );
  });

  test("selects test matching alwaysRun pattern", async () => {
    const info = mockTestInfo();
    await sollPageFixture(
      mockPage() as unknown as Page,
      mockContext() as unknown as BrowserContext,
      async () => {},
      info as unknown as TestInfo,
      { alwaysRun: ["checkout"] },
    );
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
      page as unknown as Page,
      mockContext() as unknown as BrowserContext,
      async (_p: Page) => {
        // Simulate a network response during the test via the mock's _emit.
        (page as MockPage)._emit("response", {
          url: () => "http://localhost:3000/assets/checkout-a1b2.js",
        });
      },
      info as unknown as TestInfo,
      {},
    );

    expect(addedEdges).toContainEqual({
      from: "e2e/checkout.spec.ts",
      to: "dist/assets/checkout-a1b2.js",
    });
    expect(committed).toContain("browser-test");
  });
});
