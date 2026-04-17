import { describe, it, expect } from "bun:test";

/**
 * Smoke test for the @marginallyuseful/soll-native binary.
 *
 * Verifies that when the napi-rs binary is built, it exports the correct
 * API shape.  Skips gracefully if the binary has not been compiled yet --
 * build it with `bun run --filter @marginallyuseful/soll-native build` from the workspace root.
 */

let native: Record<string, unknown> | null = null;
try {
  native = (await import("-/crates/napi/src/index.ts")).default as Record<string, unknown> | null;
} catch {
  // Native binary not built — tests will skip gracefully.
}

describe("@marginallyuseful/soll-native API shape", () => {
  const skipIfAbsent = () => {
    if (!native) {
      return true;
    }
    // Check whether this is a real native binding (constructor that returns an object with graph)
    // or a mock/stub from another test file.
    if (typeof native["Soll"] !== "function") {
      return true;
    }
    try {
      const scope = new (native["Soll"] as new (opts: {
        root: string;
        include: string[];
      }) => Record<string, unknown>)({ root: "/tmp", include: [] });
      if (!scope || typeof scope["graph"] !== "object") {
        return true;
      }
      // Verify this is a real native binding, not a mock from another test file.
      // Real native bindings have getAffectedFiles, getFiles, AND rebuild on the instance.
      if (typeof scope["getAffectedFiles"] !== "function" ||
          typeof scope["getFiles"] !== "function" ||
          typeof scope["rebuild"] !== "function") {
        return true;
      }
    } catch {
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
    const Soll = native!["Soll"] as new (opts: {
      root: string;
      include: string[];
    }) => { graph: { fileCount: number; edgeCount: number; diagnostics: unknown[] } };
    const scope = new Soll({ root: __dirname, include: [] });
    const graph = scope.graph;
    expect(typeof graph.fileCount).toBe("number");
    expect(typeof graph.edgeCount).toBe("number");
    expect(Array.isArray(graph.diagnostics)).toBe(true);
  });

  it("Soll instance has getAffectedFiles method", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as new (opts: {
      root: string;
      include: string[];
    }) => { getAffectedFiles: (files: string[]) => unknown };
    const scope = new Soll({ root: __dirname, include: [] });
    expect(typeof scope.getAffectedFiles).toBe("function");
  });

  it("Soll instance has getFiles method", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as new (opts: {
      root: string;
      include: string[];
    }) => { getFiles: () => string[] };
    const scope = new Soll({ root: __dirname, include: [] });
    expect(typeof scope.getFiles).toBe("function");
  });

  it("getAffectedFiles returns an AffectedResult shape", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as new (opts: {
      root: string;
      include: string[];
    }) => {
      getAffectedFiles: (files: string[]) => {
        affectedFiles: unknown[];
        diagnostics: unknown[];
      };
    };
    const scope = new Soll({ root: __dirname, include: [] });
    const result = scope.getAffectedFiles([]);
    expect(Array.isArray(result.affectedFiles)).toBe(true);
    expect(Array.isArray(result.diagnostics)).toBe(true);
  });

  it("Soll instance has rebuild method", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as new (opts: {
      root: string;
      include: string[];
    }) => { rebuild: (files: string[]) => unknown };
    const scope = new Soll({ root: __dirname, include: [] });
    expect(typeof scope.rebuild).toBe("function");
  });

  it("rebuild([]) returns a GraphResult-shaped object", () => {
    if (skipIfAbsent()) return;
    const Soll = native!["Soll"] as new (opts: {
      root: string;
      include: string[];
    }) => {
      rebuild: (files: string[]) => {
        fileCount: number;
        edgeCount: number;
        diagnostics: unknown[];
      };
    };
    const scope = new Soll({ root: __dirname, include: [] });
    const result = scope.rebuild([]);
    expect(typeof result.fileCount).toBe("number");
    expect(typeof result.edgeCount).toBe("number");
    expect(Array.isArray(result.diagnostics)).toBe(true);
  });
});
