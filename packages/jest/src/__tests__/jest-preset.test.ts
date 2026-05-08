import { describe, test, expect } from "bun:test";
import * as path from "path";

describe("jest-preset — configuration", () => {
  test("jest-preset exports testSequencer and watchPlugins with correct values", () => {
    const mod = require("-/packages/jest/src/jest-preset.ts");
    // ESM default export: bun's require() wraps it as { default: ... }
    const preset = mod.default ?? mod;

    // testSequencer
    expect(preset).toHaveProperty("testSequencer");
    expect(preset.testSequencer).toContain("sequencer");
    expect(path.isAbsolute(preset.testSequencer)).toBe(true);

    // watchPlugins
    expect(preset).toHaveProperty("watchPlugins");
    expect(Array.isArray(preset.watchPlugins)).toBe(true);
    expect(preset.watchPlugins).toHaveLength(1);
    expect(preset.watchPlugins[0]).toContain("watch-plugin");
    expect(path.isAbsolute(preset.watchPlugins[0])).toBe(true);
  });
});
