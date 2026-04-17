import { describe, test, expect, vi, beforeEach } from "vitest";

// Mock native addon for git helpers and index module before importing sequencer
vi.mock("-/crates/napi/src/index.ts", () => ({
  Soll: vi.fn(),
  getChangedFiles: vi.fn(),
  getGitRoot: vi.fn((cwd?: string) => cwd ?? ""),
}));

vi.mock("-/packages/vitest/src/index.ts", () => ({
  getAffectedTests: vi.fn(),
}));

// Mock vitest/node — we provide a minimal BaseSequencer so the sequencer can extend it
vi.mock("vitest/node", () => {
  class BaseSequencer {
    ctx: { config: Record<string, unknown> };
    constructor(ctx: { config: Record<string, unknown> }) {
      this.ctx = ctx;
    }
    async sort(files: unknown[]): Promise<unknown[]> {
      return files;
    }
    async shard(files: unknown[]): Promise<unknown[]> {
      return files;
    }
  }
  return { BaseSequencer };
});

const { getChangedFiles, getGitRoot } = await import(
  "-/crates/napi/src/index.ts"
);
const { getAffectedTests } = await import("-/packages/vitest/src/index.ts");
const { default: SollSequencer } = await import(
  "-/packages/vitest/src/sequencer.ts"
);

type MockFn = ReturnType<typeof vi.fn>;

const mockedGetChangedFiles = getChangedFiles as unknown as MockFn;
const mockedGetGitRoot = getGitRoot as unknown as MockFn;
const mockedGetAffectedTests = getAffectedTests as unknown as MockFn;

/** Creates a minimal TestSpecification-like object for testing. */
function makeSpec(filePath: string) {
  return { moduleId: filePath };
}

/** Creates a sequencer instance with the given vitest context config. */
function createSequencer(
  configOverrides?: Record<string, unknown>
): InstanceType<typeof SollSequencer> {
  const ctx = {
    config: {
      root: "/project",
      watch: false,
      changed: undefined,
      ...configOverrides,
    },
  };
  return new SollSequencer(ctx as never);
}

describe("sequencer — SollSequencer", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockedGetGitRoot.mockImplementation((cwd?: string) => cwd ?? "");
  });

  test("sequencer filters tests to only affected files", async () => {
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
    });

    const sequencer = createSequencer();
    const files = [
      makeSpec("/project/src/__tests__/a.test.ts"),
      makeSpec("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(files as never);
    expect(result).toHaveLength(1);
    expect((result[0] as { moduleId: string }).moduleId).toBe(
      "/project/src/__tests__/a.test.ts"
    );
  });

  test("sequencer passes test paths to getAffectedTests", async () => {
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
    });

    const sequencer = createSequencer();
    const files = [
      makeSpec("/project/src/__tests__/a.test.ts"),
      makeSpec("/project/src/__tests__/b.test.ts"),
    ];

    await sequencer.sort(files as never);

    expect(mockedGetAffectedTests).toHaveBeenCalledWith({
      root: "/project",
      changedFiles: ["/project/src/a.ts"],
      tests: [
        "/project/src/__tests__/a.test.ts",
        "/project/src/__tests__/b.test.ts",
      ],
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

    const sequencer = createSequencer();
    const files = [
      makeSpec("/project/src/__tests__/a.test.ts"),
      makeSpec("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(files as never);
    expect(result).toHaveLength(2);
  });

  test("sequencer exits with 0 when no tests are affected in non-watch mode", async () => {
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = vi
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

    try {
      const sequencer = createSequencer({ watch: false });
      const files = [
        makeSpec("/project/src/__tests__/a.test.ts"),
        makeSpec("/project/src/__tests__/b.test.ts"),
      ];

      await sequencer.sort(files as never);
      expect(mockExit).toHaveBeenCalledWith(0);
    } finally {
      mockExit.mockRestore();
    }
  });

  test("sequencer returns empty array (no process.exit) in watch mode when no tests affected", async () => {
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = vi
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

    try {
      const sequencer = createSequencer({ watch: true });
      const files = [
        makeSpec("/project/src/__tests__/a.test.ts"),
        makeSpec("/project/src/__tests__/b.test.ts"),
      ];

      const result = await sequencer.sort(files as never);
      expect(result).toHaveLength(0);
      expect(mockExit).not.toHaveBeenCalled();
    } finally {
      mockExit.mockRestore();
    }
  });

  test("sequencer uses config.root for git root discovery", async () => {
    mockedGetGitRoot.mockReturnValue("/monorepo");
    mockedGetChangedFiles.mockReturnValue([]);
    mockedGetAffectedTests.mockReturnValue({
      affectedTestFiles: [],
    });

    const mockExit = vi
      .spyOn(process, "exit")
      .mockImplementation(() => undefined as never);

    try {
      const sequencer = createSequencer({ root: "/monorepo/apps/web" });
      const files = [makeSpec("/monorepo/apps/web/src/test.ts")];

      await sequencer.sort(files as never);

      expect(mockedGetGitRoot).toHaveBeenCalledWith("/monorepo/apps/web");
      expect(mockedGetChangedFiles).toHaveBeenCalledWith("/monorepo");
    } finally {
      mockExit.mockRestore();
    }
  });

  test("sequencer returns empty array for empty test list", async () => {
    const sequencer = createSequencer();
    const result = await sequencer.sort([]);
    expect(result).toEqual([]);
  });

  test("sequencer returns all tests when config.changed is false (run-all)", async () => {
    const sequencer = createSequencer({ changed: false });
    const files = [
      makeSpec("/project/src/__tests__/a.test.ts"),
      makeSpec("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(files as never);
    expect(result).toHaveLength(2);
    expect(mockedGetAffectedTests).not.toHaveBeenCalled();
    expect(mockedGetChangedFiles).not.toHaveBeenCalled();
  });

  test("sequencer falls back to all tests when git/graph throws", async () => {
    mockedGetGitRoot.mockImplementation(() => {
      throw new Error("not a git repo");
    });

    const sequencer = createSequencer();
    const files = [
      makeSpec("/project/src/__tests__/a.test.ts"),
      makeSpec("/project/src/__tests__/b.test.ts"),
    ];

    const result = await sequencer.sort(files as never);
    expect(result).toHaveLength(2);
  });
});
