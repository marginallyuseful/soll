import { describe, test, expect, mock } from "bun:test";
import * as pathUtils from "-/crates/napi/src/path-utils.ts";

// Pass the real path-utils through; the mock only bridges the `-/` tsconfig
// path alias that bun test cannot resolve.
mock.module("-/crates/napi/src/path-utils.ts", () => pathUtils);

// Dynamic import so scanner resolves after mock registration.
const { scanBuildDir } = await import("-/packages/turbopack/src/scanner.ts");

/** In-memory filesystem for testing. */
type MockFs = Map<string, string>;

function createMockFs(files: Record<string, string>): MockFs {
  return new Map(Object.entries(files));
}

/** Adapts a MockFs into the file reader interface expected by scanBuildDir. */
function mockFileReader(fs: MockFs) {
  return {
    readFile(path: string): string | null {
      return fs.get(path) ?? null;
    },
    readDir(dir: string): Array<{ name: string; isDirectory: boolean }> {
      const prefix = dir.endsWith("/") ? dir : dir + "/";
      const entries = new Map<string, boolean>();
      for (const key of fs.keys()) {
        if (!key.startsWith(prefix)) continue;
        const rest = key.slice(prefix.length);
        const slash = rest.indexOf("/");
        if (slash === -1) {
          entries.set(rest, false);
        } else {
          entries.set(rest.slice(0, slash), true);
        }
      }
      return [...entries.entries()].map(([name, isDir]) => ({
        name,
        isDirectory: isDir,
      }));
    },
    exists(path: string): boolean {
      return fs.has(path);
    },
  };
}

/** Standard sourcemap with turbopack-prefixed sources. */
function turbopackMap(sources: string[]): string {
  return JSON.stringify({ version: 3, sources, mappings: "" });
}

/** Index-format sourcemap with sections. */
function indexMap(sectionSources: string[][]): string {
  return JSON.stringify({
    version: 3,
    sections: sectionSources.map((sources) => ({
      offset: { line: 0, column: 0 },
      map: { version: 3, sources, mappings: "" },
    })),
  });
}

/** JS file content with a sourceMappingURL comment. */
function jsWithMapUrl(code: string, mapFileName: string): string {
  return `${code}\n//# sourceMappingURL=${mapFileName}`;
}

describe("scanBuildDir", () => {
  test("extracts single chunk with turbopack sources", () => {
    const fs = createMockFs({
      ".next/static/chunks/abc123.js": jsWithMapUrl("console.log('app')", "abc123.js.map"),
      ".next/static/chunks/abc123.js.map": turbopackMap([
        "turbopack:///[project]/src/app.tsx",
        "turbopack:///[project]/src/lib/utils.ts",
        "turbopack:///[next]/dist/compiled/react/index.js",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.chunkPath).toBe(".next/static/chunks/abc123.js");
    expect(result[0]!.sourceFiles).toEqual(["src/app.tsx", "src/lib/utils.ts"]);
    expect(result[0]!.contentHash).toHaveLength(16); // 8 bytes as hex
  });

  test("follows sourceMappingURL with different filename (split naming)", () => {
    const fs = createMockFs({
      ".next/static/chunks/550c83a2.js": jsWithMapUrl("chunk()", "5371d7a0.js.map"),
      ".next/static/chunks/5371d7a0.js.map": turbopackMap([
        "turbopack:///[project]/src/components/Card.tsx",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/components/Card.tsx"]);
  });

  test("handles index-format sourcemaps", () => {
    const fs = createMockFs({
      ".next/server/app/page.js": jsWithMapUrl("page()", "page.js.map"),
      ".next/server/app/page.js.map": indexMap([
        ["turbopack:///[project]/src/app/page.tsx"],
        ["turbopack:///[project]/src/lib/data.ts"],
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/app/page.tsx", "src/lib/data.ts"]);
  });

  test("skips chunks with only framework/runtime sources", () => {
    const fs = createMockFs({
      ".next/static/chunks/framework.js": jsWithMapUrl("react()", "framework.js.map"),
      ".next/static/chunks/framework.js.map": turbopackMap([
        "turbopack:///[next]/dist/compiled/react/index.js",
        "turbopack:///[turbopack]/runtime.js",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(0);
  });

  test("filters node_modules from sources", () => {
    const fs = createMockFs({
      ".next/static/chunks/vendor.js": jsWithMapUrl("vendor()", "vendor.js.map"),
      ".next/static/chunks/vendor.js.map": turbopackMap([
        "turbopack:///[project]/src/app.tsx",
        "turbopack:///[project]/node_modules/react/index.js",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/app.tsx"]);
  });

  test("handles multiple chunks across directories", () => {
    const fs = createMockFs({
      ".next/static/chunks/client.js": jsWithMapUrl("client()", "client.js.map"),
      ".next/static/chunks/client.js.map": turbopackMap([
        "turbopack:///[project]/src/components/Card.tsx",
      ]),
      ".next/server/chunks/server.js": jsWithMapUrl("server()", "server.js.map"),
      ".next/server/chunks/server.js.map": turbopackMap(["turbopack:///[project]/src/lib/data.ts"]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(2);
    const paths = result.map((r) => r.chunkPath).sort();
    expect(paths).toEqual([".next/server/chunks/server.js", ".next/static/chunks/client.js"]);
  });

  test("skips JS files with no sourcemap", () => {
    const fs = createMockFs({
      ".next/static/chunks/no-map.js": "console.log('no map')",
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(0);
  });

  test("falls back to .js.map when no sourceMappingURL comment", () => {
    const fs = createMockFs({
      ".next/server/chunks/fallback.js": "server()",
      ".next/server/chunks/fallback.js.map": turbopackMap([
        "turbopack:///[project]/src/api/route.ts",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/api/route.ts"]);
  });

  test("strips __nextjs-internal-proxy.mjs from virtual modules", () => {
    const fs = createMockFs({
      ".next/static/chunks/proxy.js": jsWithMapUrl("proxy()", "proxy.js.map"),
      ".next/static/chunks/proxy.js.map": turbopackMap([
        "turbopack:///[project]/src/components/Card.tsx/__nextjs-internal-proxy.mjs",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/components/Card.tsx"]);
  });

  test("deduplicates source files within a chunk", () => {
    const fs = createMockFs({
      ".next/static/chunks/dup.js": jsWithMapUrl("dup()", "dup.js.map"),
      ".next/static/chunks/dup.js.map": turbopackMap([
        "turbopack:///[project]/src/app.tsx",
        "turbopack:///[project]/src/app.tsx",
      ]),
    });

    const result = scanBuildDir(".next", "/repo", mockFileReader(fs));

    expect(result).toHaveLength(1);
    expect(result[0]!.sourceFiles).toEqual(["src/app.tsx"]);
  });

  test("content hash differs for different chunk content", () => {
    const map = turbopackMap(["turbopack:///[project]/src/a.ts"]);
    const fs1 = createMockFs({
      ".next/static/chunks/a.js": jsWithMapUrl("version_1()", "a.js.map"),
      ".next/static/chunks/a.js.map": map,
    });
    const fs2 = createMockFs({
      ".next/static/chunks/a.js": jsWithMapUrl("version_2()", "a.js.map"),
      ".next/static/chunks/a.js.map": map,
    });

    const r1 = scanBuildDir(".next", "/repo", mockFileReader(fs1));
    const r2 = scanBuildDir(".next", "/repo", mockFileReader(fs2));

    expect(r1[0]!.contentHash).not.toEqual(r2[0]!.contentHash);
  });
});
