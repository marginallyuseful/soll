import type { Test, TestContext } from "@jest/test-result";

// Mock native addon for git helpers and index module before importing sequencer
jest.mock("-/crates/napi/src/index.ts", () => ({
  Soll: jest.fn(),
  getChangedFiles: jest.fn(),
  getGitRoot: jest.fn((cwd?: string) => cwd ?? ""),
}));

jest.mock("-/packages/jest/src/index.ts", () => ({
  getAffectedTests: jest.fn(),
}));

import { getChangedFiles, getGitRoot } from "-/crates/napi/src/index.ts";
import { getAffectedTests } from "-/packages/jest/src/index.ts";
import SollSequencer from "-/packages/jest/src/sequencer.ts";
import type { TestSequencerOptions } from "@jest/test-sequencer";

/** Default sequencer options with passWithNoTests disabled. */
function sequencerOptions(overrides?: Partial<TestSequencerOptions["globalConfig"]>): TestSequencerOptions {
  return {
    contexts: [] as unknown as ReadonlyArray<TestContext>,
    globalConfig: { passWithNoTests: false, ...overrides } as TestSequencerOptions["globalConfig"],
  };
}

const mockedGetChangedFiles = getChangedFiles as jest.MockedFunction<
  typeof getChangedFiles
>;
const mockedGetGitRoot = getGitRoot as jest.MockedFunction<
  typeof getGitRoot
>;
const mockedGetAffectedTests = getAffectedTests as jest.MockedFunction<
  typeof getAffectedTests
>;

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
    jest.clearAllMocks();
  });

  test("sequencer filters tests to only affected files", async () => {
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetAffectedTests.mockReturnValue({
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
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
    });

    const sequencer = new SollSequencer(sequencerOptions());
    const tests = [
      makeTest("/project/src/__tests__/a.test.ts"),
      makeTest("/project/src/__tests__/b.test.ts"),
    ];

    await sequencer.sort(tests);

    expect(mockedGetAffectedTests).toHaveBeenCalledWith({
      root: "/project",
      changedFiles: ["/project/src/a.ts"],
      tests: ["/project/src/__tests__/a.test.ts", "/project/src/__tests__/b.test.ts"],
    });
  });

  test("sequencer returns all tests when all are affected", async () => {
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetAffectedTests.mockReturnValue({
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
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = jest
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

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
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = jest
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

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
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = jest
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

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
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = jest
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

    try {
      const sequencer = new SollSequencer(sequencerOptions());
      const test = makeTest("/custom/root/test.ts");
      (test.context.config as { rootDir: string }).rootDir = "/custom/root";

      await sequencer.sort([test]);

      expect(mockedGetChangedFiles).toHaveBeenCalledWith("/custom/root");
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
    mockedGetGitRoot.mockReturnValue("/repo");
    mockedGetChangedFiles.mockReturnValue(["/repo/apps/automerge/src/a.ts"]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: ["/repo/apps/automerge/src/__tests__/a.test.ts"],
    });

    const mockExit = jest
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

    try {
      const sequencer = new SollSequencer(sequencerOptions());
      const test = makeTest("/repo/apps/automerge/src/__tests__/a.test.ts");
      (test.context.config as { rootDir: string }).rootDir = "/repo/apps/automerge";

      await sequencer.sort([test]);

      expect(mockedGetGitRoot).toHaveBeenCalledWith("/repo/apps/automerge");
      expect(mockedGetChangedFiles).toHaveBeenCalledWith("/repo");
    } finally {
      mockedGetGitRoot.mockImplementation((cwd?: string) => cwd ?? "");
      mockExit.mockRestore();
    }
  });

  test("sequencer returns empty array (no process.exit) in watch mode when no tests affected", async () => {
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = jest
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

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

  test("sequencer returns empty array (no process.exit) in watchAll mode when no tests affected", async () => {
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = jest
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

    try {
      const sequencer = new SollSequencer(
        sequencerOptions({ passWithNoTests: false, watchAll: true })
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
      expect(mockedGetAffectedTests).not.toHaveBeenCalled();
    } finally {
      process.argv = originalArgv;
    }
  });
});
