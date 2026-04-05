/**
 * OSS integration scenarios for symbol-granularity mode.
 *
 * ┌─────────────────────────────────────────────────────────────────┐
 * │  HOW TO READ THESE TESTS                                        │
 * │                                                                 │
 * │  Symbol granularity mode (granularity: 'symbol') returns not   │
 * │  just the affected test FILES but also which specific test      │
 * │  CASES inside those files are affected.                         │
 * │                                                                 │
 * │  This allows running "jest --testNamePattern=..." to skip       │
 * │  individual it() blocks rather than running entire test files.  │
 * │                                                                 │
 * │  Each scenario uses vercel/swr since it is already cloned by    │
 * │  the swr.oss.test.ts suite.                                     │
 * │                                                                 │
 * │  To run:                                                        │
 * │    pnpm --filter @file-scopr/native build          (once)                 │
 * │    pnpm --filter @file-scopr/jest test:oss                      │
 * └─────────────────────────────────────────────────────────────────┘
 */

import * as path from "path";
import * as fs from "fs";
import { getAffectedTests } from "../../index";
import {
  CloneManager,
  ossEnabled,
  buildNativeAvailable,
  collectTypeScriptFiles,
} from "./harness";
import { SWR } from "./pinned-repos";

// ── Suite-level skip guards ──────────────────────────────────────────────────

const SKIP_REASON_ENV = "Set FILESCOPE_OSS=1 to run OSS integration tests";
const SKIP_REASON_NATIVE = "Native binary not built — run: pnpm --filter @file-scopr/native build";

// ── Shared repo state ────────────────────────────────────────────────────────

let repoRoot: string;
let allFiles: string[];

const TEST_PATTERN = /\.(test|spec)\.[jt]sx?$/;

beforeAll(async () => {
  if (!ossEnabled() || !buildNativeAvailable()) return;
  // Reuse swr clone if already available; otherwise clone it.
  repoRoot = await CloneManager.ensure(SWR.name, SWR.url, SWR.commit);
  allFiles = collectTypeScriptFiles(repoRoot);
});

// Helper: run getAffectedTests with symbol granularity.
// File discovery is handled automatically by the native addon via git.
function runSymbol(changedFiles: string[]) {
  return getAffectedTests({
    root: repoRoot,
    changedFiles,
    granularity: "symbol",
  });
}

// Helper: run getAffectedTests with file granularity (for comparison).
// File discovery is handled automatically by the native addon via git.
function runFile(changedFiles: string[]) {
  return getAffectedTests({
    root: repoRoot,
    changedFiles,
    granularity: "file",
  });
}

// ── SC-S-01: Change a named export function ───────────────────────────────────
//
// Scenario:  A developer changes a single named export function in a source file.
//
// Changed:   The first non-test source file in src/ that exists.
//
// Expect:    result.affectedTestCases is defined.
//            result.testNamePattern is set (may be the no-match sentinel if
//            no test cases reference the changed symbol by name).
//            result.affectedTestFiles is consistent with file-granularity mode
//            (same or fewer files).
//
// Why:       Symbol mode must produce the correct shape.  Even if the parser
//            cannot identify specific test cases (e.g. due to dynamic test
//            name construction), the result must be well-formed.

describe("symbol granularity | SC-S-01 change a named-export source file", () => {
  let result: ReturnType<typeof runSymbol>;
  let fileResult: ReturnType<typeof runFile>;
  let sourceFile: string;

  beforeAll(() => {
    if (!ossEnabled() || !buildNativeAvailable()) return;

    const sourceFiles = allFiles.filter(
      (f) => !TEST_PATTERN.test(f) && f.includes(`${path.sep}src${path.sep}`)
    );
    sourceFile = sourceFiles[0] ?? allFiles.filter((f) => !TEST_PATTERN.test(f))[0]!;

    result = runSymbol([sourceFile]);
    fileResult = runFile([sourceFile]);
  });

  it("result.affectedTestCases is defined (symbol mode is active)", () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);

    // affectedTestCases is set by computeSymbolGranularityResult.
    expect(result.affectedTestCases).toBeDefined();
    console.log(
      `[SC-S-01] Changed: ${path.relative(repoRoot, sourceFile)}\n` +
        `          Symbol-mode affected test cases: ${result.affectedTestCases?.length ?? 0}\n` +
        `          File-mode affected test files: ${fileResult.affectedTestFiles.length}`
    );
  });

  it("result.testNamePattern is defined (may be $^ if no named cases found)", () => {
    if (!ossEnabled() || !buildNativeAvailable()) return;
    expect(result.testNamePattern).toBeDefined();
    expect(typeof result.testNamePattern).toBe("string");
  });

  it("symbol-mode affected files are a subset of file-mode affected files", () => {
    if (!ossEnabled() || !buildNativeAvailable()) return;
    // Symbol mode should never produce MORE affected test files than file mode.
    // (It may produce fewer, or the same.)
    const symbolFileSet = new Set(result.affectedTestFiles);
    const fileFileSet = new Set(fileResult.affectedTestFiles);
    for (const f of symbolFileSet) {
      expect(fileFileSet.has(f)).toBe(true);
    }
  });
});

// ── SC-S-02: Change multiple source files simultaneously ─────────────────────
//
// Scenario:  A developer changes two different source files in the same commit.
//
// Changed:   First and second non-test source files in src/.
//
// Expect:    result.affectedTestCases is defined.
//            testNamePattern covers test cases from both changed files
//            (it is the union).
//            result.affectedTestFiles is the union of both individual results.
//
// Why:       Multi-file symbol-mode changes must accumulate test cases from
//            all changed files, not just the last one.

describe("symbol granularity | SC-S-02 change multiple source files", () => {
  let resultBoth: ReturnType<typeof runSymbol>;
  let resultA: ReturnType<typeof runSymbol>;
  let resultB: ReturnType<typeof runSymbol>;

  beforeAll(() => {
    if (!ossEnabled() || !buildNativeAvailable()) return;

    const sourceFiles = allFiles.filter(
      (f) => !TEST_PATTERN.test(f) && f.includes(`${path.sep}src${path.sep}`)
    );
    if (sourceFiles.length < 2) return;

    const fileA = sourceFiles[0]!;
    const fileB = sourceFiles[1]!;

    resultA = runSymbol([fileA]);
    resultB = runSymbol([fileB]);
    resultBoth = runSymbol([fileA, fileB]);
  });

  it("affectedTestCases is defined for multi-file change", () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);
    const sourceFiles = allFiles.filter(
      (f) => !TEST_PATTERN.test(f) && f.includes(`${path.sep}src${path.sep}`)
    );
    if (sourceFiles.length < 2) return;

    expect(resultBoth.affectedTestCases).toBeDefined();
    console.log(
      `[SC-S-02] A: ${resultA.affectedTestCases?.length ?? 0} cases, ` +
        `B: ${resultB.affectedTestCases?.length ?? 0} cases, ` +
        `both: ${resultBoth.affectedTestCases?.length ?? 0} cases`
    );
  });

  it("combined affected files ≥ max of individual results", () => {
    if (!ossEnabled() || !buildNativeAvailable()) return;
    const sourceFiles = allFiles.filter(
      (f) => !TEST_PATTERN.test(f) && f.includes(`${path.sep}src${path.sep}`)
    );
    if (sourceFiles.length < 2) return;

    const maxIndividual = Math.max(
      resultA.affectedTestFiles.length,
      resultB.affectedTestFiles.length
    );
    expect(resultBoth.affectedTestFiles.length).toBeGreaterThanOrEqual(maxIndividual);
  });
});

// ── SC-S-04: Default export fallback ─────────────────────────────────────────
//
// Scenario:  A developer changes a file whose primary export is a default
//            export (e.g. a React component or a class).
//
// Changed:   A source file that has 'export default' (found by scanning src/).
//
// Expect:    The result falls back to file-level behaviour:
//            - affectedTestFiles is non-empty (or empty if no consumers)
//            - affectedTestCases is defined but may be empty
//            - testNamePattern is "$^" if no named cases could be extracted
//
// Why:       Default exports cannot be matched to test case names reliably
//            (tests say things like `import Component from './Foo'` but the
//            test name is "renders correctly").  The safe fallback is to run
//            the entire affected test file.
//
// Note:      This test documents the expected behaviour rather than asserting
//            a specific output, because the parser may or may not extract
//            test cases depending on the test file's structure.

describe("symbol granularity | SC-S-04 default export fallback", () => {
  let result: ReturnType<typeof runSymbol>;
  let defaultExportFile: string | null;

  beforeAll(() => {
    if (!ossEnabled() || !buildNativeAvailable()) return;

    // Find a file that has `export default` in its source.
    const sourceFiles = allFiles.filter(
      (f) => !TEST_PATTERN.test(f) && f.includes(`${path.sep}src${path.sep}`)
    );
    for (const f of sourceFiles) {
      try {
        const content = fs.readFileSync(f, "utf-8");
        if (content.includes("export default")) {
          defaultExportFile = f;
          break;
        }
      } catch {
        // skip unreadable files
      }
    }

    if (!defaultExportFile) return;
    result = runSymbol([defaultExportFile]);
  });

  it("result is well-formed even for default-export files", () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);
    if (!defaultExportFile) {
      console.warn("[SC-S-04] No default-export file found in swr/src — skipping");
      return;
    }

    expect(result.affectedTestCases).toBeDefined();
    expect(result.testNamePattern).toBeDefined();
    expect(Array.isArray(result.affectedTestFiles)).toBe(true);

    console.log(
      `[SC-S-04] Changed: ${path.relative(repoRoot, defaultExportFile)}\n` +
        `          Affected test cases: ${result.affectedTestCases?.length ?? 0}\n` +
        `          testNamePattern: "${result.testNamePattern}"\n` +
        `          affectedTestFiles: ${result.affectedTestFiles.length}`
    );
  });
});
