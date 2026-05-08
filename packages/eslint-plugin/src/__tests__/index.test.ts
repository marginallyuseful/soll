import { describe, test, expect } from "bun:test";
import plugin from "../index.ts";

describe("plugin shape", () => {
  test("exports a meta object with name and version", () => {
    expect(plugin.meta).toBeDefined();
    expect(plugin.meta?.name).toBe("@marginallyuseful/soll-eslint-plugin");
    expect(typeof plugin.meta?.version).toBe("string");
  });

  test("exports rules and configs records", () => {
    expect(plugin.rules).toBeDefined();
    expect(plugin.configs).toBeDefined();
  });
});
