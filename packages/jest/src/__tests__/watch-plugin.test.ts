import { describe, test, expect } from "bun:test";
import { JestHook } from "jest-watcher";
import SollWatchPlugin from "-/packages/jest/src/watch-plugin.ts";

describe("watch-plugin — SollWatchPlugin", () => {
  test("getUsageInfo returns key and prompt", () => {
    const plugin = new SollWatchPlugin({
      config: {} as any,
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

  test("shouldRunTestSuite always returns true (sequencer handles filtering)", async () => {
    const plugin = new SollWatchPlugin({
      config: {} as any,
      stdin: process.stdin,
      stdout: process.stdout,
    });

    const hook = new JestHook();
    plugin.apply(hook.getSubscriber());

    const emitter = hook.getEmitter();

    const result1 = await emitter.shouldRunTestSuite({
      testPath: "/repo/src/__tests__/a.test.ts",
      config: {} as any,
    });
    const result2 = await emitter.shouldRunTestSuite({
      testPath: "/repo/src/__tests__/b.test.ts",
      config: {} as any,
    });

    expect(result1).toBe(true);
    expect(result2).toBe(true);
  });
});
