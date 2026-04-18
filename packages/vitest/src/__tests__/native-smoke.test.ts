import { describe, it, expect, beforeAll } from "vitest";
import * as path from "path";

/**
 * Smoke test for the @marginallyuseful/soll-native binary.
 *
 * Verifies that when the napi-rs binary is built, it exports the correct
 * API shape.  Skips gracefully if the binary has not been compiled yet —
 * build it with `bun run --filter @marginallyuseful/soll-native build` from the workspace root.
 */

// Dynamic import so the module-level throw doesn't crash the test file.
let native: typeof import("-/crates/napi/src/index.ts") | null = null;

beforeAll(async () => {
  try {
    native = await import("-/crates/napi/src/index.ts");
  } catch {
    // Binary not built — tests will skip gracefully.
  }
});

const testDir = path.dirname(new URL(import.meta.url).pathname);

describe("@marginallyuseful/soll-native API shape", () => {
  const skipIfAbsent = () => {
    if (!native) {
      return true;
    }
    return false;
  };

  it("loads without throwing (skips if binary not built)", () => {
    if (skipIfAbsent()) {
      console.log(
        "Skipping native smoke tests — binary not built. Run: bun run --filter @marginallyuseful/soll-native build"
      );
      return;
    }
    expect(native).not.toBeNull();
  });

  it("exports Soll as a constructor", () => {
    if (skipIfAbsent()) return;
    expect(typeof native!["Soll"]).toBe("function");
  });

  it("Soll constructor accepts options and exposes graph getter", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as unknown as new (opts: {
      root: string;
      include: string[];
    }) => { graph: { fileCount: number; edgeCount: number; diagnostics: unknown[] } };
    const scope = new Soll({ root: testDir, include: [] });
    const graph = scope.graph;
    expect(typeof graph.fileCount).toBe("number");
    expect(typeof graph.edgeCount).toBe("number");
    expect(Array.isArray(graph.diagnostics)).toBe(true);
  });

  it("Soll instance has getAffectedFiles method", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as unknown as new (opts: {
      root: string;
      include: string[];
    }) => { getAffectedFiles: (files: string[]) => unknown };
    const scope = new Soll({ root: testDir, include: [] });
    expect(typeof scope.getAffectedFiles).toBe("function");
  });

  it("Soll instance has getFiles method", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as unknown as new (opts: {
      root: string;
      include: string[];
    }) => { getFiles: () => string[] };
    const scope = new Soll({ root: testDir, include: [] });
    expect(typeof scope.getFiles).toBe("function");
  });

  it("getAffectedFiles returns an AffectedResult shape", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as unknown as new (opts: {
      root: string;
      include: string[];
    }) => {
      getAffectedFiles: (files: string[]) => {
        affectedFiles: unknown[];
        diagnostics: unknown[];
      };
    };
    const scope = new Soll({ root: testDir, include: [] });
    const result = scope.getAffectedFiles([]);
    expect(Array.isArray(result.affectedFiles)).toBe(true);
    expect(Array.isArray(result.diagnostics)).toBe(true);
  });

  it("Soll instance has rebuild method", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as unknown as new (opts: {
      root: string;
      include: string[];
    }) => { rebuild: (files: string[]) => unknown };
    const scope = new Soll({ root: testDir, include: [] });
    expect(typeof scope.rebuild).toBe("function");
  });

  it("rebuild([]) returns a GraphResult-shaped object", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as unknown as new (opts: {
      root: string;
      include: string[];
    }) => {
      rebuild: (files: string[]) => {
        fileCount: number;
        edgeCount: number;
        diagnostics: unknown[];
      };
    };
    const scope = new Soll({ root: testDir, include: [] });
    const result = scope.rebuild([]);
    expect(typeof result.fileCount).toBe("number");
    expect(typeof result.edgeCount).toBe("number");
    expect(Array.isArray(result.diagnostics)).toBe(true);
  });
});
