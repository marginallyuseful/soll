/**
 * Native addon loader for the filescope napi bindings.
 *
 * Detects the current platform and architecture, loads the corresponding
 * pre-built `.node` file from `../native/`, and re-exports typed bindings
 * for the graph engine functions.
 *
 * Throws a hard error if the addon is missing for the current platform —
 * this is intentional so that misconfigured environments fail fast rather
 * than silently returning empty results.
 */

import * as path from "path";

// ── Types matching crates/napi/src/conversions.rs ────────────────────────────

/** Options passed to `buildGraph` to construct the import graph. */
export interface NativeGraphOptions {
  /** Workspace root directory (absolute path). */
  root: string;
  /** Glob patterns or explicit file paths to include in the graph. */
  include: string[];
  /** Optional glob pattern for identifying test files. */
  testPattern?: string;
}

/** A file entry in the affected set returned by the native addon. */
export interface NativeAffectedFile {
  /** Git-root-relative file path. */
  path: string;
  /** Whether this file is a test file. */
  isTestFile: boolean;
}

/** A diagnostic message from the native addon. */
export interface NativeDiagnostic {
  /** Machine-readable error code (e.g. `"CycleDetected"`). */
  code: string;
  /** Human-readable error message. */
  message: string;
  /** Optional file path where the error originated. */
  file?: string;
  /** Optional suggestion for fixing the issue. */
  help?: string;
}

/** Result of building the import graph. */
export interface NativeGraphResult {
  /** Number of file nodes in the graph. */
  fileCount: number;
  /** Number of directed edges in the graph. */
  edgeCount: number;
  /** Number of file nodes classified as test files. */
  testFileCount: number;
  /** Diagnostics produced during parsing and resolution. */
  diagnostics: NativeDiagnostic[];
}

/** Result of an affected-set computation. */
export interface NativeAffectedResult {
  /** All affected files (changed + transitive dependents). */
  affectedFiles: NativeAffectedFile[];
  /** Affected test files only. */
  affectedTestFiles: NativeAffectedFile[];
  /** Diagnostics produced during computation. */
  diagnostics: NativeDiagnostic[];
}

/** A specific test case affected by a change, at symbol granularity. */
export interface NativeAffectedTestCase {
  /** Path to the test file containing this test case. */
  filePath: string;
  /** The test name string (e.g. the argument to `it()` or `test()`). */
  testName: string;
  /** The kind of test block: `"describe"`, `"it"`, or `"test"`. */
  kind: string;
  /** Symbol names from affected files that this test case uses. */
  affectedSymbols: string[];
}

/** Shape of the native addon module after `require()`. */
interface NativeAddon {
  buildGraph(options: NativeGraphOptions): NativeGraphResult;
  getAffectedTests(changedFiles: string[]): NativeAffectedResult;
  getAffectedTestCases(changedFiles: string[]): NativeAffectedTestCase[];
}

// ── Platform detection & loading ─────────────────────────────────────────────

/**
 * Maps `process.platform` + `process.arch` to the addon filename suffix.
 *
 * Only platforms with pre-built addons are listed. Unsupported combinations
 * produce a clear error at load time.
 */
function addonFilename(): string {
  const platform = process.platform;
  const arch = process.arch;

  const key = `${platform}-${arch}`;
  const supported: Record<string, string> = {
    "darwin-arm64": "filescope.darwin-arm64.node",
    "darwin-x64": "filescope.darwin-x64.node",
    "linux-x64": "filescope.linux-x64.node",
    "linux-arm64": "filescope.linux-arm64.node",
    "win32-x64": "filescope.win32-x64.node",
  };

  const filename = supported[key];
  if (!filename) {
    throw new Error(
      `@file-scopr/jest: unsupported platform ${key}. ` +
        `Pre-built native addons are available for: ${Object.keys(supported).join(", ")}.`
    );
  }
  return filename;
}

/**
 * Loads the native addon for the current platform.
 *
 * Throws immediately if the `.node` file is missing — this is a hard
 * requirement, not a graceful fallback.
 */
function loadAddon(): NativeAddon {
  const filename = addonFilename();
  const addonPath = path.resolve(__dirname, "..", "native", filename);

  try {
    return require(addonPath) as NativeAddon;
  } catch (err: unknown) {
    const message =
      err instanceof Error ? err.message : String(err);
    throw new Error(
      `@file-scopr/jest: failed to load native addon at ${addonPath}. ${message}`
    );
  }
}

const addon = loadAddon();

// ── Exported bindings ────────────────────────────────────────────────────────

/** Builds the import graph from the provided options. */
export const buildGraph: NativeAddon["buildGraph"] = (options) =>
  addon.buildGraph(options);

/** Returns affected test files for the given changed files. */
export const getAffectedTests: NativeAddon["getAffectedTests"] = (
  changedFiles
) => addon.getAffectedTests(changedFiles);

/** Returns affected test cases at symbol granularity. */
export const getAffectedTestCases: NativeAddon["getAffectedTestCases"] = (
  changedFiles
) => addon.getAffectedTestCases(changedFiles);
