import type { Test } from "@jest/test-result";

// Mock native addon for git helpers and index module before importing sequencer
jest.mock("-/crates/napi/index.js", () => ({
  FileScope: jest.fn(),
  getChangedFiles: jest.fn(),
  getGitRoot: jest.fn((cwd: string) => cwd),
}));

jest.mock("-/packages/jest/src/index.ts", () => ({
  getAffectedTests: jest.fn(),
}));

import { getChangedFiles } from "-/crates/napi/index.js";
import { getAffectedTests } from "-/packages/jest/src/index.ts";
import FileScoprSequencer from "-/packages/jest/src/sequencer.ts";

const mockedGetChangedFiles = getChangedFiles as jest.MockedFunction<
  typeof getChangedFiles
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

describe("sequencer — FileScoprSequencer", () => {
  beforeEach(() => {
    jest.clearAllMocks();
  });

  test("sequencer filters tests to only affected files", async () => {
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
    });

    const sequencer = new FileScoprSequencer();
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

    const sequencer = new FileScoprSequencer();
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

    const sequencer = new FileScoprSequencer();
    const tests = [
      makeTest("/project/src/__tests__/a.test.ts"),
      makeTest("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(tests);
    expect(result).toHaveLength(2);
  });

  test("sequencer calls process.exit(0) when no tests are affected", async () => {
    const mockExit = jest.spyOn(process, "exit").mockImplementation(() => undefined as never);
    try {
      mockedGetChangedFiles.mockReturnValue([]);
      mockedGetAffectedTests.mockReturnValue({
        affectedTestFiles: [],
      });

      const sequencer = new FileScoprSequencer();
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

  test("sequencer returns empty array for empty test list", async () => {
    const sequencer = new FileScoprSequencer();
    const result = await sequencer.sort([]);
    expect(result).toEqual([]);
  });

  test("sequencer returns all tests when --all flag is present", async () => {
    const originalArgv = process.argv;
    process.argv = [...originalArgv, "--all"];

    try {
      const sequencer = new FileScoprSequencer();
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
