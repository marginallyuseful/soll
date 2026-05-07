import { describe, it, expect } from "bun:test";
import { rewriteImportPaths } from "../index.mjs";

const REPO_ROOT = "/repo";
const WORKSPACE_PACKAGES = new Map([
  ["packages/playwright/", "@marginallyuseful/soll-playwright"],
  ["packages/jest/", "@marginallyuseful/soll-jest"],
  ["crates/napi/", "@marginallyuseful/soll-native"],
]);

function rewrite(source, sourceFileRootRel) {
  return rewriteImportPaths(source, sourceFileRootRel, REPO_ROOT, WORKSPACE_PACKAGES);
}

describe("rewriteImportPaths — cross-package -/ imports", () => {
  it("collapses an import targeting another package's entry to the bare package name", () => {
    const out = rewrite(
      'import { Soll } from "-/crates/napi/src/index.ts";',
      "packages/jest/src/index.ts",
    );
    expect(out).toBe('import { Soll } from "@marginallyuseful/soll-native";');
  });

  it("collapses a require() call to another package", () => {
    const out = rewrite(
      'const { Soll } = require("-/crates/napi/src/index.ts");',
      "packages/jest/src/index.ts",
    );
    expect(out).toBe('const { Soll } = require("@marginallyuseful/soll-native");');
  });

  it("collapses a require.resolve() call to another package", () => {
    const out = rewrite(
      'const p = require.resolve("-/crates/napi/src/index.ts");',
      "packages/jest/src/index.ts",
    );
    expect(out).toBe('const p = require.resolve("@marginallyuseful/soll-native");');
  });
});

describe("rewriteImportPaths — self-reference -/ imports", () => {
  // Self-references must not collapse to the package's bare name. At runtime
  // that re-enters the package via its public entry, which (a) returns a
  // partially-loaded `module.exports` view under CJS, and (b) misses any
  // symbol that isn't re-exported from the entry. A relative path to the
  // actual file is always safe.

  it("rewrites a sibling-file self-import to a relative .js path", () => {
    const out = rewrite(
      'import { sollPageFixture } from "-/packages/playwright/src/fixture.ts";',
      "packages/playwright/src/index.ts",
    );
    expect(out).toBe('import { sollPageFixture } from "./fixture.js";');
  });

  it("rewrites a deeper self-import to a relative .js path", () => {
    const out = rewrite(
      'import { thing } from "-/packages/playwright/src/lib/util.ts";',
      "packages/playwright/src/index.ts",
    );
    expect(out).toBe('import { thing } from "./lib/util.js";');
  });

  it("rewrites a sibling-dir self-import to an upward relative path", () => {
    const out = rewrite(
      'import { thing } from "-/packages/playwright/src/util.ts";',
      "packages/playwright/src/__tests__/foo.test.ts",
    );
    expect(out).toBe('import { thing } from "../util.js";');
  });

  it("rewrites a self-reference even when the target is the package's own entry", () => {
    // A self-import to <self>/src/index.ts would otherwise collapse to the
    // package name and trigger CJS partial-load issues. Always go relative.
    const out = rewrite(
      'import { thing } from "-/packages/playwright/src/index.ts";',
      "packages/playwright/src/util.ts",
    );
    expect(out).toBe('import { thing } from "./index.js";');
  });

  it("preserves single-quote sources", () => {
    const out = rewrite(
      "import { sollPageFixture } from '-/packages/playwright/src/fixture.ts';",
      "packages/playwright/src/index.ts",
    );
    expect(out).toBe("import { sollPageFixture } from './fixture.js';");
  });

  it("rewrites self-reference type-only imports", () => {
    const out = rewrite(
      'import type { Config } from "-/packages/playwright/src/types.ts";',
      "packages/playwright/src/index.ts",
    );
    expect(out).toBe('import type { Config } from "./types.js";');
  });

  it("rewrites self-reference re-exports", () => {
    const out = rewrite(
      'export type { Config } from "-/packages/playwright/src/types.ts";',
      "packages/playwright/src/index.ts",
    );
    expect(out).toBe('export type { Config } from "./types.js";');
  });
});

describe("rewriteImportPaths — non-package -/ paths", () => {
  it("rewrites a -/ path that doesn't match any workspace package to a relative .js path", () => {
    const out = rewrite('import { x } from "-/scripts/helper.ts";', "packages/jest/src/index.ts");
    expect(out).toBe('import { x } from "../../../scripts/helper.js";');
  });
});

describe("rewriteImportPaths — local relative .ts → .js", () => {
  it("rewrites ./foo.ts to ./foo.js", () => {
    const out = rewrite('import { x } from "./foo.ts";', "packages/jest/src/index.ts");
    expect(out).toBe('import { x } from "./foo.js";');
  });

  it("rewrites ../foo.ts to ../foo.js", () => {
    const out = rewrite('import { x } from "../shared/foo.ts";', "packages/jest/src/sub/index.ts");
    expect(out).toBe('import { x } from "../shared/foo.js";');
  });

  it("preserves quote style on local relative rewrites", () => {
    const out = rewrite("import { x } from './foo.ts';", "packages/jest/src/index.ts");
    expect(out).toBe("import { x } from './foo.js';");
  });
});

describe("rewriteImportPaths — non-matching", () => {
  it("leaves bare package specifiers alone", () => {
    const src = 'import { x } from "lodash";';
    expect(rewrite(src, "packages/jest/src/index.ts")).toBe(src);
  });

  it("leaves -/ imports without a .ts extension alone", () => {
    // The rewriter only matches `.ts` specifiers; non-.ts paths fall through
    // unchanged so non-source assets aren't accidentally renamed.
    const src = 'import data from "-/data/config.json";';
    expect(rewrite(src, "packages/jest/src/index.ts")).toBe(src);
  });
});
