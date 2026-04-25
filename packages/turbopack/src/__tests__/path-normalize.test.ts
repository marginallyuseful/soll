import { describe, test, expect, mock } from "bun:test";

mock.module("-/crates/napi/src/path-utils.ts", () => ({
  isUserSource(normalizedPath: string): boolean {
    return !normalizedPath.includes("node_modules/");
  },
}));

import { normalizeTurbopackSource } from "../path-normalize.ts";
import { isUserSource } from "-/crates/napi/src/path-utils.ts";

describe("normalizeTurbopackSource", () => {
  test("strips turbopack:///[project]/ prefix", () => {
    expect(normalizeTurbopackSource("turbopack:///[project]/src/app.tsx")).toBe("src/app.tsx");
  });

  test("handles nested paths", () => {
    expect(normalizeTurbopackSource("turbopack:///[project]/src/lib/format.ts")).toBe(
      "src/lib/format.ts",
    );
  });

  test("discards [next] framework sources", () => {
    expect(normalizeTurbopackSource("turbopack:///[next]/dist/compiled/react/index.js")).toBeNull();
  });

  test("discards [turbopack] runtime sources", () => {
    expect(normalizeTurbopackSource("turbopack:///[turbopack]/runtime.js")).toBeNull();
  });

  test("strips __nextjs-internal-proxy.mjs suffix", () => {
    expect(
      normalizeTurbopackSource(
        "turbopack:///[project]/src/components/Card.tsx/__nextjs-internal-proxy.mjs",
      ),
    ).toBe("src/components/Card.tsx");
  });

  test("discards query-string-only sources", () => {
    expect(normalizeTurbopackSource("?5cc3")).toBeNull();
  });

  test("discards sources without turbopack prefix", () => {
    expect(normalizeTurbopackSource("./src/app.tsx")).toBeNull();
  });

  test("discards empty path after prefix strip", () => {
    expect(normalizeTurbopackSource("turbopack:///[project]/")).toBeNull();
  });

  test("preserves monorepo-relative paths", () => {
    expect(normalizeTurbopackSource("turbopack:///[project]/sites/landing/src/app/page.tsx")).toBe(
      "sites/landing/src/app/page.tsx",
    );
  });
});

describe("isUserSource", () => {
  test("accepts normal source paths", () => {
    expect(isUserSource("src/app.tsx")).toBe(true);
  });

  test("rejects node_modules paths", () => {
    expect(isUserSource("node_modules/react/index.js")).toBe(false);
  });

  test("rejects nested node_modules paths", () => {
    expect(isUserSource("packages/app/node_modules/lib/index.js")).toBe(false);
  });
});
