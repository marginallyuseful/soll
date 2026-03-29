"use strict";
var __importDefault = (this && this.__importDefault) || function (mod) {
    return (mod && mod.__esModule) ? mod : { "default": mod };
};
Object.defineProperty(exports, "__esModule", { value: true });
const jest_watcher_1 = require("jest-watcher");
// Mock git, discovery, and index modules before importing watch plugin
jest.mock("../git", () => ({
    getChangedFiles: jest.fn(),
}));
jest.mock("../discovery", () => ({
    discoverSourceFiles: jest.fn(),
}));
jest.mock("../index", () => ({
    getAffectedTests: jest.fn(),
}));
const git_1 = require("../git");
const discovery_1 = require("../discovery");
const index_1 = require("../index");
const watch_plugin_1 = __importDefault(require("../watch-plugin"));
const mockedGetChangedFiles = git_1.getChangedFiles;
const mockedDiscoverSourceFiles = discovery_1.discoverSourceFiles;
const mockedGetAffectedTests = index_1.getAffectedTests;
describe("watch-plugin — FileScoprWatchPlugin", () => {
    beforeEach(() => {
        jest.clearAllMocks();
    });
    test("watch-plugin getUsageInfo returns key and prompt", () => {
        const plugin = new watch_plugin_1.default({
            config: { rootDir: "/project" },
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
    test("watch-plugin shouldRunTestSuite returns true for affected test", async () => {
        mockedDiscoverSourceFiles.mockReturnValue(["/project/src/a.ts"]);
        mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
        mockedGetAffectedTests.mockReturnValue({
            testPathPattern: "a\\.test\\.ts",
            affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
            skipped: 1,
        });
        const plugin = new watch_plugin_1.default({
            config: { rootDir: "/project" },
            stdin: process.stdin,
            stdout: process.stdout,
        });
        const hook = new jest_watcher_1.JestHook();
        plugin.apply(hook.getSubscriber());
        const shouldRun = await hook
            .getEmitter()
            .shouldRunTestSuite({ testPath: "/project/src/__tests__/a.test.ts", config: {} });
        expect(shouldRun).toBe(true);
    });
    test("watch-plugin shouldRunTestSuite returns false for unaffected test", async () => {
        mockedDiscoverSourceFiles.mockReturnValue(["/project/src/a.ts"]);
        mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
        mockedGetAffectedTests.mockReturnValue({
            testPathPattern: "a\\.test\\.ts",
            affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
            skipped: 1,
        });
        const plugin = new watch_plugin_1.default({
            config: { rootDir: "/project" },
            stdin: process.stdin,
            stdout: process.stdout,
        });
        const hook = new jest_watcher_1.JestHook();
        plugin.apply(hook.getSubscriber());
        const shouldRun = await hook
            .getEmitter()
            .shouldRunTestSuite({ testPath: "/project/src/__tests__/b.test.ts", config: {} });
        expect(shouldRun).toBe(false);
    });
    test("watch-plugin caches affected set across multiple shouldRunTestSuite calls", async () => {
        mockedDiscoverSourceFiles.mockReturnValue(["/project/src/a.ts"]);
        mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
        mockedGetAffectedTests.mockReturnValue({
            testPathPattern: "a\\.test\\.ts",
            affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
            skipped: 0,
        });
        const plugin = new watch_plugin_1.default({
            config: { rootDir: "/project" },
            stdin: process.stdin,
            stdout: process.stdout,
        });
        const hook = new jest_watcher_1.JestHook();
        plugin.apply(hook.getSubscriber());
        const emitter = hook.getEmitter();
        await emitter.shouldRunTestSuite({ testPath: "/project/test1.ts", config: {} });
        await emitter.shouldRunTestSuite({ testPath: "/project/test2.ts", config: {} });
        await emitter.shouldRunTestSuite({ testPath: "/project/test3.ts", config: {} });
        // getAffectedTests should only be called once (cached)
        expect(mockedGetAffectedTests).toHaveBeenCalledTimes(1);
    });
    test("watch-plugin invalidates cache on file change", async () => {
        mockedDiscoverSourceFiles.mockReturnValue(["/project/src/a.ts"]);
        mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
        mockedGetAffectedTests.mockReturnValue({
            testPathPattern: "a\\.test\\.ts",
            affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
            skipped: 0,
        });
        const plugin = new watch_plugin_1.default({
            config: { rootDir: "/project" },
            stdin: process.stdin,
            stdout: process.stdout,
        });
        const hook = new jest_watcher_1.JestHook();
        plugin.apply(hook.getSubscriber());
        const emitter = hook.getEmitter();
        // First call computes affected set
        await emitter.shouldRunTestSuite({ testPath: "/project/test1.ts", config: {} });
        expect(mockedGetAffectedTests).toHaveBeenCalledTimes(1);
        // Simulate file change — triggers cache invalidation
        emitter.onFileChange({ projects: [] });
        // Next call should recompute
        await emitter.shouldRunTestSuite({ testPath: "/project/test2.ts", config: {} });
        expect(mockedGetAffectedTests).toHaveBeenCalledTimes(2);
    });
    test("watch-plugin shouldRunTestSuite returns true for all suites when --watchAll is used", async () => {
        const originalArgv = process.argv;
        process.argv = [...originalArgv, "--watchAll"];
        try {
            mockedDiscoverSourceFiles.mockReturnValue(["/project/src/a.ts"]);
            mockedGetChangedFiles.mockReturnValue(["/project/src/a.ts"]);
            mockedGetAffectedTests.mockReturnValue({
                testPathPattern: "a\\.test\\.ts",
                affectedTestFiles: ["/project/src/__tests__/a.test.ts"],
                skipped: 1,
            });
            const plugin = new watch_plugin_1.default({
                config: { rootDir: "/project" },
                stdin: process.stdin,
                stdout: process.stdout,
            });
            const hook = new jest_watcher_1.JestHook();
            plugin.apply(hook.getSubscriber());
            const shouldRun = await hook
                .getEmitter()
                .shouldRunTestSuite({ testPath: "/project/src/__tests__/b.test.ts", config: {} });
            expect(shouldRun).toBe(true);
            expect(mockedGetAffectedTests).not.toHaveBeenCalled();
        }
        finally {
            process.argv = originalArgv;
        }
    });
});
//# sourceMappingURL=watch-plugin.test.js.map