import type { Test } from "@jest/test-result";

// Mock git, discovery, and index modules before importing sequencer
jest.mock("../git", () => ({
  getChangedFiles: jest.fn(),
}));

jest.mock("../discovery", () => ({
  discoverSourceFiles: jest.fn(),
}));

jest.mock("../index", () => ({
  getAffectedTests: jest.fn(),
}));

import { getChangedFiles } from "../git";
import { discoverSourceFiles } from "../discovery";
import { getAffectedTests } from "../index";
import FileScoprSequencer from "../sequencer";

const mockedGetChangedFiles = getChangedFiles as jest.MockedFunction<
  typeof getChangedFiles
>;
const mockedDiscoverSourceFiles = discoverSourceFiles as jest.MockedFunction<
  typeof discoverSourceFiles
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
    mockedDiscoverSourceFiles.mockReturnValue([
      "/project/src/a.ts",
      "/project/src/b.ts",
    ]);
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetAffectedTests.mockReturnValue({
      testPathPattern: "/project/src/__tests__/a\\.test\\.ts",
      affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
      skipped: 1,
    });

    const sequencer = new FileScoprSequencer();
    const tests = [
      makeTest("/project/src/__tests__/a.test.ts"),
      makeTest("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(tests);
    expect(result).toHaveLength(1);
    expect(result[0].path).toBe("/project/src/__tests__/a.test.ts");
  });

  test("sequencer returns all tests when all are affected", async () => {
    mockedDiscoverSourceFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetAffectedTests.mockReturnValue({
      testPathPattern: "a\\.test\\.ts|b\\.test\\.ts",
      affectedTestFiles: [
        "/project/src/__tests__/a.test.ts",
        "/project/src/__tests__/b.test.ts",
      ],
      skipped: 0,
    });

    const sequencer = new FileScoprSequencer();
    const tests = [
      makeTest("/project/src/__tests__/a.test.ts"),
      makeTest("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(tests);
    expect(result).toHaveLength(2);
  });

  test("sequencer returns empty array when no tests are affected", async () => {
    mockedDiscoverSourceFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      testPathPattern: "$^",
      affectedTestFiles: [],
      skipped: 2,
    });

    const sequencer = new FileScoprSequencer();
    const tests = [
      makeTest("/project/src/__tests__/a.test.ts"),
      makeTest("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(tests);
    expect(result).toHaveLength(0);
  });

  test("sequencer passes correct config to getAffectedTests", async () => {
    mockedDiscoverSourceFiles.mockReturnValue([
      "/project/src/index.ts",
    ]);
    mockedGetChangedFiles.mockReturnValue(["/project/src/index.ts"]);
    mockedGetAffectedTests.mockReturnValue({
      testPathPattern: "$^",
      affectedTestFiles: [],
      skipped: 0,
    });

    const sequencer = new FileScoprSequencer();
    await sequencer.sort([makeTest("/project/src/__tests__/a.test.ts")]);

    expect(mockedGetAffectedTests).toHaveBeenCalledWith({
      root: "/project",
      include: ["/project/src/index.ts"],
      changedFiles: ["/project/src/index.ts"],
    });
  });

  test("sequencer uses rootDir from first test context", async () => {
    mockedDiscoverSourceFiles.mockReturnValue([]);
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      testPathPattern: "$^",
      affectedTestFiles: [],
      skipped: 0,
    });

    const sequencer = new FileScoprSequencer();
    const test = makeTest("/custom/root/test.ts");
    (test.context.config as { rootDir: string }).rootDir = "/custom/root";

    await sequencer.sort([test]);

    expect(mockedDiscoverSourceFiles).toHaveBeenCalledWith("/custom/root");
    expect(mockedGetChangedFiles).toHaveBeenCalledWith("/custom/root");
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
