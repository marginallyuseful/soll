import { describe, test, expect, beforeEach, mock, spyOn } from "bun:test";
import type { Test, TestContext } from "@jest/test-result";
import type { TestSequencerOptions } from "@jest/test-sequencer";

// Mock native addon for git helpers and index module before importing sequencer
const mockGetChangedFiles = mock();
const mockGetGitRoot = mock((cwd?: string) => cwd ?? "");
const mockGetAffectedTests = mock();

mock.module("-/crates/napi/src/index.ts", () => ({
  default: { Soll: mock(), getChangedFiles: mockGetChangedFiles, getGitRoot: mockGetGitRoot },
  Soll: mock(),
  getChangedFiles: mockGetChangedFiles,
  getGitRoot: mockGetGitRoot,
}));

mock.module("-/packages/jest/src/index.ts", () => ({
  getAffectedTests: mockGetAffectedTests,
}));

// Mock the @jest/test-sequencer base class so SollSequencer can extend it in bun
mock.module("@jest/test-sequencer", () => {
  class MockSequencer {
    constructor(_options: TestSequencerOptions) {}
  }
  return { default: MockSequencer, TestSequencerOptions: {} };
});

const { default: SollSequencer } = await import("-/packages/jest/src/sequencer.ts");

/** Default sequencer options with passWithNoTests disabled. */
function sequencerOptions(overrides?: Partial<TestSequencerOptions["globalConfig"]>): TestSequencerOptions {
  return {
    contexts: [] as unknown as ReadonlyArray<TestContext>,
    globalConfig: { passWithNoTests: false, ...overrides } as TestSequencerOptions["globalConfig"],
  };
}

/** Creates a minimal Test object for testing. */
function makeTest(testPath: string): Test {
  return {
    path: testPath,
    context: {
      config: {
        rootDir: "/project",
      },
    },
  } as unknown as Test;
}

describe("sequencer — SollSequencer", () => {
  beforeEach(() => {
    mockGetChangedFiles.mockClear();
    mockGetGitRoot.mockClear();
    mockGetAffectedTests.mockClear();
    mockGetGitRoot.mockImplementation((cwd?: string) => cwd ?? "");
  });

  test("sequencer filters tests to only affected files", async () => {
    mockGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockGetAffectedTests.mockReturnValue({
      affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
    });

    const sequencer = new SollSequencer(sequencerOptions());
    const tests = [
      makeTest("/project/src/__tests__/a.test.ts"),
      makeTest("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(tests);
    expect(result).toHaveLength(1);
    expect(result[0]?.path).toBe("/project/src/__tests__/a.test.ts");
  });

  test("sequencer passes test paths to getAffectedTests", async () => {
    mockGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockGetAffectedTests.mockReturnValue({
      affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
    });

    const sequencer = new SollSequencer(sequencerOptions());
    const tests = [
      makeTest("/project/src/__tests__/a.test.ts"),
      makeTest("/project/src/__tests__/b.test.ts"),
    ];

    await sequencer.sort(tests);

    expect(mockGetAffectedTests).toHaveBeenCalledWith({
      root: "/project",
      changedFiles: ["/project/src/a.ts"],
      tests: ["/project/src/__tests__/a.test.ts", "/project/src/__tests__/b.test.ts"],
    });
  });

  test("sequencer returns all tests when all are affected", async () => {
    mockGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockGetAffectedTests.mockReturnValue({
      affectedTestFiles: [
        "/project/src/__tests__/a.test.ts",
        "/project/src/__tests__/b.test.ts",
      ],
    });

    const sequencer = new SollSequencer(sequencerOptions());
    const tests = [
      makeTest("/project/src/__tests__/a.test.ts"),
      makeTest("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(tests);
    expect(result).toHaveLength(2);
  });

  test("sequencer exits with 0 when no tests are affected (no globalConfig)", async () => {
    mockGetChangedFiles.mockReturnValue([]);
    mockGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

    try {
      const sequencer = new SollSequencer(sequencerOptions());
      const tests = [
        makeTest("/project/src/__tests__/a.test.ts"),
        makeTest("/project/src/__tests__/b.test.ts"),
      ];

      await sequencer.sort(tests);
      expect(mockExit).toHaveBeenCalledWith(0);
    } finally {
      mockExit.mockRestore();
    }
  });

  test("sequencer exits with 0 when no tests affected and passWithNoTests is false (Jest 30+)", async () => {
    mockGetChangedFiles.mockReturnValue([]);
    mockGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

    try {
      const sequencer = new SollSequencer(sequencerOptions({ passWithNoTests: false }));
      const tests = [
        makeTest("/project/src/__tests__/a.test.ts"),
        makeTest("/project/src/__tests__/b.test.ts"),
      ];

      await sequencer.sort(tests);
      expect(mockExit).toHaveBeenCalledWith(0);
    } finally {
      mockExit.mockRestore();
    }
  });

  test("sequencer returns empty array when no tests affected and passWithNoTests is true (Jest 30+)", async () => {
    mockGetChangedFiles.mockReturnValue([]);
    mockGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

    try {
      const sequencer = new SollSequencer(sequencerOptions({ passWithNoTests: true }));
      const tests = [
        makeTest("/project/src/__tests__/a.test.ts"),
        makeTest("/project/src/__tests__/b.test.ts"),
      ];

      const result = await sequencer.sort(tests);
      expect(result).toHaveLength(0);
      expect(mockExit).not.toHaveBeenCalled();
    } finally {
      mockExit.mockRestore();
    }
  });

  test("sequencer uses rootDir from first test context", async () => {
    mockGetChangedFiles.mockReturnValue([]);
    mockGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

    try {
      const sequencer = new SollSequencer(sequencerOptions());
      const t = makeTest("/custom/root/test.ts");
      (t.context.config as { rootDir: string }).rootDir = "/custom/root";

      await sequencer.sort([t]);

      expect(mockGetChangedFiles).toHaveBeenCalledWith("/custom/root");
    } finally {
      mockExit.mockRestore();
    }
  });

  test("sequencer returns empty array for empty test list", async () => {
    const sequencer = new SollSequencer(sequencerOptions());
    const result = await sequencer.sort([]);
    expect(result).toEqual([]);
  });

  test("sequencer passes gitRoot (not rootDir) to getChangedFiles in monorepo", async () => {
    // Regression: rootDir is a subdirectory (e.g. apps/automerge), not the git root.
    // getChangedFiles must receive the git root, not rootDir.
    mockGetGitRoot.mockReturnValue("/repo");
    mockGetChangedFiles.mockReturnValue(["/repo/apps/automerge/src/a.ts"]);
    mockGetAffectedTests.mockReturnValue({
      affectedTestFiles: ["/repo/apps/automerge/src/__tests__/a.test.ts"],
    });

    const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

    try {
      const sequencer = new SollSequencer(sequencerOptions());
      const t = makeTest("/repo/apps/automerge/src/__tests__/a.test.ts");
      (t.context.config as { rootDir: string }).rootDir = "/repo/apps/automerge";

      await sequencer.sort([t]);

      expect(mockGetGitRoot).toHaveBeenCalledWith("/repo/apps/automerge");
      expect(mockGetChangedFiles).toHaveBeenCalledWith("/repo");
    } finally {
      mockGetGitRoot.mockImplementation((cwd?: string) => cwd ?? "");
      mockExit.mockRestore();
    }
  });

  test("sequencer returns empty array (no process.exit) in watch mode when no tests affected", async () => {
    mockGetChangedFiles.mockReturnValue([]);
    mockGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

    try {
      const sequencer = new SollSequencer(
        sequencerOptions({ passWithNoTests: false, watch: true })
      );
      const tests = [
        makeTest("/project/src/__tests__/a.test.ts"),
        makeTest("/project/src/__tests__/b.test.ts"),
      ];

      const result = await sequencer.sort(tests);
      expect(result).toHaveLength(0);
      expect(mockExit).not.toHaveBeenCalled();
    } finally {
      mockExit.mockRestore();
    }
  });

  test("sequencer returns all tests in watchAll mode (skips filtering)", async () => {
    const sequencer = new SollSequencer(
      sequencerOptions({ watchAll: true })
    );
    const tests = [
      makeTest("/project/src/__tests__/a.test.ts"),
      makeTest("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(tests);
    expect(result).toHaveLength(2);
    expect(mockGetAffectedTests).not.toHaveBeenCalled();
    expect(mockGetChangedFiles).not.toHaveBeenCalled();
  });

  test("sequencer returns all tests when --all flag is present", async () => {
    const originalArgv = process.argv;
    process.argv = [...originalArgv, "--all"];

    try {
      const sequencer = new SollSequencer(sequencerOptions());
      const tests = [
        makeTest("/project/src/__tests__/a.test.ts"),
        makeTest("/project/src/__tests__/b.test.ts"),
      ];

      const result = await sequencer.sort(tests);
      expect(result).toHaveLength(2);
      expect(mockGetAffectedTests).not.toHaveBeenCalled();
    } finally {
      process.argv = originalArgv;
    }
  });
});
