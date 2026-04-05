import { JestHook } from "jest-watcher";

// Mock git module before importing watch plugin
jest.mock("../git", () => ({
  getChangedFiles: jest.fn(),
  getGitRoot: jest.fn((cwd: string) => cwd),
}));

// Mock the native addon
const mockGetAffectedFiles = jest.fn(() => ({
  affectedFiles: [] as { path: string }[],
  diagnostics: [],
}));

jest.mock("@file-scopr/native", () => ({
  FileScope: jest.fn().mockImplementation(() => ({
    graph: { fileCount: 0, edgeCount: 0, diagnostics: [] },
    getAffectedFiles: mockGetAffectedFiles,
    getFiles: jest.fn(() => []),
  })),
}));

import { getChangedFiles } from "../git";
import FileScoprWatchPlugin from "../watch-plugin";

const mockedGetChangedFiles = getChangedFiles as jest.MockedFunction<
  typeof getChangedFiles
>;

describe("watch-plugin — FileScoprWatchPlugin", () => {
  beforeEach(() => {
    jest.clearAllMocks();
    mockGetAffectedFiles.mockReturnValue({
      affectedFiles: [],
      diagnostics: [],
    });
  });

  test("watch-plugin getUsageInfo returns key and prompt", () => {
    const plugin = new FileScoprWatchPlugin({
      config: { rootDir: "/project" } as any,
      stdin: process.stdin,
      stdout: process.stdout,
    });

    const info = plugin.getUsageInfo();
    expect(info).toHaveProperty("key");
    expect(info).toHaveProperty("prompt");
    expect(typeof info.key).toBe("string");
    expect(info.key.length).toBeGreaterThan(0);
    expect(typeof info.prompt).toBe("string");
    expect(info.prompt.length).toBeGreaterThan(0);
  });

  test("watch-plugin shouldRunTestSuite returns true for affected test after file change", async () => {
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockGetAffectedFiles.mockReturnValue({
      affectedFiles: [{ path: "src/__tests__/a.test.ts" }],
      diagnostics: [],
    });

    const plugin = new FileScoprWatchPlugin({
      config: { rootDir: "/project" } as any,
      stdin: process.stdin,
      stdout: process.stdout,
    });

    const hook = new JestHook();
    plugin.apply(hook.getSubscriber());

    const emitter = hook.getEmitter();
    emitter.onFileChange({ projects: [] as any });

    const shouldRun = await emitter
      .shouldRunTestSuite({ testPath: "/project/src/__tests__/a.test.ts", config: {} as any });
    expect(shouldRun).toBe(true);
  });

  test("watch-plugin shouldRunTestSuite returns false for unaffected test after file change", async () => {
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockGetAffectedFiles.mockReturnValue({
      affectedFiles: [{ path: "src/__tests__/a.test.ts" }],
      diagnostics: [],
    });

    const plugin = new FileScoprWatchPlugin({
      config: { rootDir: "/project" } as any,
      stdin: process.stdin,
      stdout: process.stdout,
    });

    const hook = new JestHook();
    plugin.apply(hook.getSubscriber());

    const emitter = hook.getEmitter();
    emitter.onFileChange({ projects: [] as any });

    const shouldRun = await emitter
      .shouldRunTestSuite({ testPath: "/project/src/__tests__/b.test.ts", config: {} as any });
    expect(shouldRun).toBe(false);
  });

  test("watch-plugin computes affected set once per file change, not per shouldRunTestSuite", async () => {
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockGetAffectedFiles.mockReturnValue({
      affectedFiles: [{ path: "src/__tests__/a.test.ts" }],
      diagnostics: [],
    });

    const plugin = new FileScoprWatchPlugin({
      config: { rootDir: "/project" } as any,
      stdin: process.stdin,
      stdout: process.stdout,
    });

    const hook = new JestHook();
    plugin.apply(hook.getSubscriber());

    const emitter = hook.getEmitter();
    emitter.onFileChange({ projects: [] as any });

    await emitter.shouldRunTestSuite({ testPath: "/project/test1.ts", config: {} as any });
    await emitter.shouldRunTestSuite({ testPath: "/project/test2.ts", config: {} as any });
    await emitter.shouldRunTestSuite({ testPath: "/project/test3.ts", config: {} as any });

    expect(mockGetAffectedFiles).toHaveBeenCalledTimes(1);
  });

  test("watch-plugin recomputes affected set on each file change", async () => {
    mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
    mockGetAffectedFiles.mockReturnValue({
      affectedFiles: [{ path: "src/__tests__/a.test.ts" }],
      diagnostics: [],
    });

    const plugin = new FileScoprWatchPlugin({
      config: { rootDir: "/project" } as any,
      stdin: process.stdin,
      stdout: process.stdout,
    });

    const hook = new JestHook();
    plugin.apply(hook.getSubscriber());

    const emitter = hook.getEmitter();
    emitter.onFileChange({ projects: [] as any });
    expect(mockGetAffectedFiles).toHaveBeenCalledTimes(1);

    emitter.onFileChange({ projects: [] as any });
    expect(mockGetAffectedFiles).toHaveBeenCalledTimes(2);
  });

  test("watch-plugin shouldRunTestSuite returns true when no file change has occurred yet", async () => {
    const plugin = new FileScoprWatchPlugin({
      config: { rootDir: "/project" } as any,
      stdin: process.stdin,
      stdout: process.stdout,
    });

    const hook = new JestHook();
    plugin.apply(hook.getSubscriber());

    const shouldRun = await hook
      .getEmitter()
      .shouldRunTestSuite({ testPath: "/project/src/__tests__/b.test.ts", config: {} as any });
    expect(shouldRun).toBe(true);
    expect(mockGetAffectedFiles).not.toHaveBeenCalled();
  });

  test("watch-plugin shouldRunTestSuite returns true for all suites when --watchAll is used", async () => {
    const originalArgv = process.argv;
    process.argv = [...originalArgv, "--watchAll"];

    try {
      mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);

      const plugin = new FileScoprWatchPlugin({
        config: { rootDir: "/project" } as any,
        stdin: process.stdin,
        stdout: process.stdout,
      });

      const hook = new JestHook();
      plugin.apply(hook.getSubscriber());

      const emitter = hook.getEmitter();
      emitter.onFileChange({ projects: [] as any });

      const shouldRun = await emitter
        .shouldRunTestSuite({ testPath: "/project/src/__tests__/b.test.ts", config: {} as any });
      expect(shouldRun).toBe(true);
    } finally {
      process.argv = originalArgv;
    }
  });
});
