/**
 * Smoke test for the @file-scopr/native binary.
 *
 * Verifies that when the napi-rs binary is built, it exports the correct
 * API shape.  Skips gracefully if the binary has not been compiled yet —
 * build it with `pnpm --filter @file-scopr/native build` from the workspace root.
 */

describe("@file-scopr/native API shape", () => {
  let native: Record<string, unknown> | null = null;

  beforeAll(() => {
    try {
      // eslint-disable-next-line @typescript-eslint/no-require-imports
      native = require("@file-scopr/native");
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
        "Skipping native smoke tests — binary not built. Run: pnpm --filter @file-scopr/native build"
      );
      return;
    }
    expect(native).not.toBeNull();
  });

  it("exports FileScope as a constructor", () => {
    if (skipIfAbsent()) return;
    expect(typeof native!["FileScope"]).toBe("function");
  });

  it("FileScope constructor accepts options and exposes graph getter", () => {
    if (skipIfAbsent()) return;
    const FileScope = native!["FileScope"] as new (opts: {
      root: string;
      include: string[];
    }) => { graph: { fileCount: number; edgeCount: number; diagnostics: unknown[] } };
    const scope = new FileScope({ root: __dirname, include: [] });
    const graph = scope.graph;
    expect(typeof graph.fileCount).toBe("number");
    expect(typeof graph.edgeCount).toBe("number");
    expect(Array.isArray(graph.diagnostics)).toBe(true);
  });

  it("FileScope instance has getAffectedFiles method", () => {
    if (skipIfAbsent()) return;
    const FileScope = native!["FileScope"] as new (opts: {
      root: string;
      include: string[];
    }) => { getAffectedFiles: (files: string[]) => unknown };
    const scope = new FileScope({ root: __dirname, include: [] });
    expect(typeof scope.getAffectedFiles).toBe("function");
  });

  it("FileScope instance has getAffectedTests method", () => {
    if (skipIfAbsent()) return;
    const FileScope = native!["FileScope"] as new (opts: {
      root: string;
      include: string[];
    }) => { getAffectedTests: (files: string[]) => unknown };
    const scope = new FileScope({ root: __dirname, include: [] });
    expect(typeof scope.getAffectedTests).toBe("function");
  });

  it("getAffectedTests returns an AffectedResult shape", () => {
    if (skipIfAbsent()) return;
    const FileScope = native!["FileScope"] as new (opts: {
      root: string;
      include: string[];
    }) => {
      getAffectedTests: (files: string[]) => {
        affectedFiles: unknown[];
        affectedTestFiles: unknown[];
        diagnostics: unknown[];
      };
    };
    const scope = new FileScope({ root: __dirname, include: [] });
    const result = scope.getAffectedTests([]);
    expect(Array.isArray(result.affectedFiles)).toBe(true);
    expect(Array.isArray(result.affectedTestFiles)).toBe(true);
    expect(Array.isArray(result.diagnostics)).toBe(true);
  });
});
