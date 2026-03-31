/**
 * Smoke test for the @file-scopr/native binary.
 *
 * Verifies that when the napi-rs binary is built, it exports the correct
 * API shape.  Skips gracefully if the binary has not been compiled yet —
 * build it with `scripts/build-native.sh` from the workspace root.
 */

describe("@file-scopr/native API shape", () => {
  let native: Record<string, unknown> | null = null;

  beforeAll(() => {
    try {
      // eslint-disable-next-line @typescript-eslint/no-require-imports
      native = require("../native");
    } catch {
      native = null;
    }
  });

  const skipIfAbsent = () => {
    if (!native) {
      return true;
    }
    return false;
  };

  it("loads without throwing (skips if binary not built)", () => {
    if (skipIfAbsent()) {
      console.log(
        "Skipping native smoke tests — binary not built. Run scripts/build-native.sh first."
      );
      return;
    }
    expect(native).not.toBeNull();
  });

  it("exports buildGraph as a function", () => {
    if (skipIfAbsent()) return;
    expect(typeof native!.buildGraph).toBe("function");
  });

  it("exports getAffectedTests as a function", () => {
    if (skipIfAbsent()) return;
    expect(typeof native!.getAffectedTests).toBe("function");
  });

  it("exports getAffectedTestCases as a function", () => {
    if (skipIfAbsent()) return;
    expect(typeof native!.getAffectedTestCases).toBe("function");
  });

  it("buildGraph accepts an options object and returns fileCount/edgeCount", () => {
    if (skipIfAbsent()) return;
    const buildGraph = native!.buildGraph as (opts: {
      root: string;
      include: string[];
    }) => { fileCount: number; edgeCount: number; diagnostics: unknown[] };
    const result = buildGraph({ root: __dirname, include: [] });
    expect(typeof result.fileCount).toBe("number");
    expect(typeof result.edgeCount).toBe("number");
    expect(Array.isArray(result.diagnostics)).toBe(true);
  });

  it("getAffectedTests called after buildGraph returns an AffectedResult", () => {
    if (skipIfAbsent()) return;
    const buildGraph = native!.buildGraph as (opts: {
      root: string;
      include: string[];
    }) => unknown;
    buildGraph({ root: __dirname, include: [] });

    const getAffectedTests = native!.getAffectedTests as (
      files: string[]
    ) => {
      affectedFiles: unknown[];
      affectedTestFiles: unknown[];
      diagnostics: unknown[];
    };
    const result = getAffectedTests([]);
    expect(Array.isArray(result.affectedFiles)).toBe(true);
    expect(Array.isArray(result.affectedTestFiles)).toBe(true);
    expect(Array.isArray(result.diagnostics)).toBe(true);
  });
});
