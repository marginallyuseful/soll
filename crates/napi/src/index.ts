/**
 * Platform-aware loader for the soll-native native addon.
 *
 * Resolution order:
 *   1. Prebuilt .node file co-located with this package (placed by build.mjs)
 *   2. Debug build output under <workspace-root>/target/debug/
 *   3. Release build output under <workspace-root>/target/release/
 *
 * If none are found, throws a descriptive error pointing to the build script.
 */

import { join, resolve } from "path";
import { existsSync } from "fs";

/** Options for building the import graph from a set of source files. */
export interface GraphOptions {
  /** Workspace root directory (absolute path). */
  root: string;
  /**
   * Explicit list of file paths to include in the graph.
   * When empty, files are discovered automatically via git.
   */
  include: string[];
}

/** A file node in the affected set. */
export interface AffectedFile {
  /** Git-root-relative file path. */
  path: string;
}

/** A diagnostic message produced during graph building or resolution. */
export interface Diagnostic {
  /** Machine-readable error code (e.g. 'ParseError', 'CycleDetected'). */
  code: string;
  /** Human-readable description of the issue. */
  message: string;
  /** File where the issue was found (if known). */
  file?: string;
  /** Suggestion for fixing the issue (if available). */
  help?: string;
}

/** Result of a buildGraph() call. */
export interface GraphResult {
  /** Number of file nodes in the built graph. */
  fileCount: number;
  /** Number of directed import edges in the graph. */
  edgeCount: number;
  /** Any diagnostics collected during parsing and resolution. */
  diagnostics: Diagnostic[];
}

/**
 * Result of an affected-set computation.
 * Returned by getAffectedFiles().
 */
export interface AffectedResult {
  /**
   * All files transitively affected by the changed files.
   */
  affectedFiles: AffectedFile[];
  /** Any diagnostics collected during the computation. */
  diagnostics: Diagnostic[];
}

/** Shape of the native addon exports loaded from the .node binary. */
interface NativeBindings {
  Soll: new (options: GraphOptions) => SollInstance;
  getGitRoot: (dir: string) => string;
  getChangedFiles: (root: string, baseBranch?: string) => string[];
}

/** Instance returned by `new Soll(options)`. */
export interface SollInstance {
  readonly graph: GraphResult;
  rebuild(changedFiles: string[]): GraphResult;
  getAffectedFiles(changedFiles: string[]): AffectedResult;
  getFiles(): string[];
}

const { platform, arch } = process;

/** Maps Node.js platform/arch to the expected .node filename. */
function platformFilename(): string | null {
  const key = `${platform}-${arch}`;
  const map: Record<string, string> = {
    "darwin-arm64": "soll-native.darwin-arm64.node",
    "linux-x64": "soll-native.linux-x64-gnu.node",
    "linux-arm64": "soll-native.linux-arm64-gnu.node",
    "win32-x64": "soll-native.win32-x64-msvc.node",
  };
  return map[key] ?? null;
}

/** Package root is one directory up from src/. */
const packageRoot = resolve(__dirname, "..");

/** Workspace root is 2 directories up from crates/napi/. */
const workspaceRoot = resolve(packageRoot, "..", "..");

const filename = platformFilename();

const candidates: string[] = [
  // 1. Prebuilt alongside package root (placed by `node build.mjs`)
  filename ? join(packageRoot, filename) : null,
  // 2. Generic prebuilt name
  join(packageRoot, "soll-native.node"),
  // 3. Raw cargo debug output (macOS dylib)
  join(workspaceRoot, "target", "debug", "libsoll_napi.dylib"),
  // 4. Raw cargo debug output (Linux .so)
  join(workspaceRoot, "target", "debug", "libsoll_napi.so"),
  // 5. Raw cargo debug output (Windows .dll)
  join(workspaceRoot, "target", "debug", "soll_napi.dll"),
  // 6. Release builds
  join(workspaceRoot, "target", "release", "libsoll_napi.dylib"),
  join(workspaceRoot, "target", "release", "libsoll_napi.so"),
  join(workspaceRoot, "target", "release", "soll_napi.dll"),
].filter((c): c is string => c !== null);

let nativeBinding: NativeBindings | null = null;
const errors: string[] = [];

for (const candidate of candidates) {
  if (!existsSync(candidate)) continue;
  try {
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    nativeBinding = require(candidate) as NativeBindings;
    break;
  } catch (err) {
    errors.push(`  ${candidate}: ${(err as Error).message}`);
  }
}

if (!nativeBinding) {
  const tried = candidates.map((c) => `  - ${c}`).join("\n");
  const errDetail = errors.length ? `\nErrors:\n${errors.join("\n")}` : "";
  throw new Error(
    `@marginallyuseful/soll-native: could not load the native binary.\n` +
      `Tried:\n${tried}\n\n` +
      `Build it first:\n  pnpm --filter @marginallyuseful/soll-native build\n` +
      `(run from the workspace root)${errDetail}`
  );
}

/**
 * Import graph engine for computing affected file sets.
 *
 * Construct with `new Soll(options)` to parse files and build
 * the import graph, then call query methods to compute affected sets.
 *
 * Each instance is self-contained — no module-level state is shared.
 *
 * @example
 * ```ts
 * const scope = new Soll({ root: '/repo', include: files });
 * console.log(scope.graph.edgeCount);
 * const affected = scope.getAffectedFiles(['src/utils.ts']);
 * ```
 */
export const Soll = nativeBinding.Soll;

/**
 * Returns the git repository root for a directory.
 *
 * Walks up from `dir` to find the `.git` directory, then returns the
 * canonicalized working directory path. Throws if `dir` is not inside
 * a git repository.
 */
export const getGitRoot = nativeBinding.getGitRoot;

/**
 * Returns all files changed since the merge-base with the default branch.
 *
 * Combines committed changes (since merge-base with main/master), uncommitted
 * changes (staged + unstaged), and untracked files. Returns absolute paths.
 *
 * When `baseBranch` is omitted, auto-detects the default branch (main or master).
 */
export const getChangedFiles = nativeBinding.getChangedFiles;

export default nativeBinding;
