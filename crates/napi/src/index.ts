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
  /**
   * Provision names to enable before graph construction.
   * Each name is passed to `SollConfig.enable_provision` (kebab-case,
   * e.g. `"bundler"`, `"browser-test"`).
   */
  enable?: string[];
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

/**
 * A single annotation entry on a graph node.
 *
 * Annotations are typed key-value metadata attached to file nodes during
 * graph construction (e.g. barrel classification). The `value` field carries
 * the raw postcard-serialised bytes; consumers that know the schema for a
 * given `key` can deserialise them with the appropriate type.
 */
export interface JsAnnotation {
  /** Human-readable annotation key (e.g. `"barrel"`, `"symbols"`). */
  key: string;
  /** Postcard-serialised value bytes. Opaque to this layer. */
  value: number[];
}

/** A resolved import statement, as returned by `getFileFacts`. */
export interface ResolvedImport {
  /** The original import specifier string (e.g. `"./utils"` or `"react"`). */
  specifier: string;
  /** Root-relative path to the resolved file, or `null` for external/unresolved. */
  resolvedPath: string | null;
  /** Package name for external imports (e.g. `"react"`), or `null` otherwise. */
  externalPackage: string | null;
  /** Import classification. */
  kind: "resolved" | "unresolved" | "external" | "type_only" | "dynamic" | "side_effect";
  /** Whether this is `import type { … }` or `import { type … }`. */
  isTypeOnly: boolean;
}

/** A single export declaration, as returned by `getFileFacts`. */
export interface ExportRecord {
  /** Export kind. */
  kind: "named" | "default" | "re_export_named" | "re_export_wildcard" | "re_export_namespace";
  /** Exported binding names visible to importers. */
  names: string[];
  /** Source specifier for re-exports; `null` for local exports. */
  source: string | null;
  /** Whether this is `export type { … }`. */
  isTypeOnly: boolean;
}

/**
 * One entry in the `getFileFacts` result, parallel to the input `paths` array.
 *
 * `status === "ok"` means the file was found and parsed successfully.
 * `status === "not_found"` means the file does not exist on disk; `imports`,
 * `exports`, and `annotations` are always empty in that case.
 *
 * `path` is always normalised to the workspace-root-relative form regardless
 * of the input shape. `diagnostics` carries parser/resolver diagnostics for
 * this file and may be non-empty even when `status === "ok"`.
 */
export type FileFactsEntry =
  | {
      status: "ok";
      path: string;
      imports: ResolvedImport[];
      exports: ExportRecord[];
      annotations: JsAnnotation[];
      diagnostics: Diagnostic[];
    }
  | {
      status: "not_found";
      path: string;
      imports: [];
      exports: [];
      annotations: [];
      diagnostics: Diagnostic[];
    };

/** A parsed @soll-generated header from a dist file. */
export interface ParsedHeader {
  /** Root-relative source paths from @soll-source lines. */
  sources: string[];
  /** Hex hash from @soll-hash line, or null if absent. */
  hash: string | null;
}

/** Shape of the native addon exports loaded from the .node binary. */
interface NativeBindings {
  Soll: new (options: GraphOptions) => SollInstance;
  getGitRoot: (dir?: string) => string;
  getChangedFiles: (root: string, baseBranch?: string) => string[];
}

/** Instance returned by `new Soll(options)`. */
export interface SollInstance {
  readonly graph: GraphResult;
  rebuild(changedFiles: string[]): GraphResult;
  getAffectedFiles(changedFiles: string[]): AffectedResult;
  getFiles(): string[];
  /**
   * Returns all file paths identified as test entry points.
   *
   * A file is a test entry point if it has an import edge to a node
   * annotated with `"bun_config"` (placed by `BunConfigReducer`).
   * Used by the `@soll/bun` preload script to distinguish test files
   * from non-test dependencies that happen to match test patterns.
   */
  getTestFiles(): string[];
  /**
   * Parses the @soll-generated header from a dist file on disk.
   * Returns null when no complete header is found.
   */
  getGeneratedHeader(distPath: string): ParsedHeader | null;
  /**
   * Computes the full input hash for a generated dist file using the graph.
   * Returns a 16-char hex string. Throws if dist file is not in the graph.
   */
  computeGeneratedHash(distPath: string, sources: string[]): string;
  /**
   * Stamps content with a @soll-generated header. Pure string manipulation.
   * Throws if the extension is not recognised.
   */
  stampGeneratedContent(
    content: string,
    sources: string[],
    hash: string,
    extension: string,
  ): string;
  /**
   * Adds a file node to the graph with plugin-scoped tracking.
   *
   * The node is created in the live graph and recorded for later
   * persistence via `commit(pluginName)`.
   */
  addNode(path: string, options: { plugin: string; annotations?: Record<string, string> }): void;
  /**
   * Adds a directed edge between two files, auto-creating nodes if needed.
   *
   * When `options.plugin` is provided, the edge is recorded for later
   * persistence via `commit(pluginName)`.
   */
  addEdge(from: string, to: string, options?: { plugin?: string }): void;
  /**
   * Persists plugin-scoped mutations to the plugin store on disk.
   *
   * For "browser-test", merges with any existing snapshot. For other
   * plugins, writes a fresh snapshot replacing the previous one.
   */
  commit(pluginName: string): void;
  /**
   * Enables browser test selection for a named integration.
   *
   * Loads the plugin snapshot for the integration, adding all recorded
   * nodes and edges to the graph so `getAffectedFiles` naturally includes
   * test files that loaded affected chunks. This is the primary API —
   * after calling `enable("playwright")`, use `getAffectedFiles` without
   * dealing with overlays or edges.
   */
  enable(name: string): void;
  /**
   * Returns resolved import/export facts for each path in `paths`.
   *
   * `paths` may be absolute or root-relative. The result array is parallel
   * to `paths`: index N of the result corresponds to index N of `paths`.
   *
   * Each file is freshly parsed and resolved on every call. Files that do
   * not exist on disk return `{ status: "not_found" }` rather than throwing.
   * The graph is never mutated.
   *
   * **Limitation:** runs only the built-in reducers composed from `SollConfig`.
   * Plugin-contributed reducers (Kotlin, PHP, Rust, GHA, framework aliases) are
   * not active, so non-TS/TSX files will under-resolve. Use `getAffectedFiles`
   * if you need full-fidelity resolution for those languages.
   */
  getFileFacts(paths: string[]): FileFactsEntry[];
  /**
   * Returns resolved import/export facts for **every** file in the graph.
   *
   * Optional `extras` is a list of file paths (absolute or root-relative) to
   * force-include. Each is checked against the filesystem; missing files are
   * silently dropped, files already in the graph are no-ops, and new files
   * trigger an internal rebuild that mutates the graph (subsequent
   * `getAffectedFiles` calls also see them).
   *
   * Always returns the full graph. Filter on the JS side if you only care
   * about specific files. Each entry has `status: "ok"` — missing extras
   * drop out before the walk so `not_found` is unused.
   *
   * Per-entry `diagnostics` is empty here; aggregate build diagnostics live
   * on `soll.graph.diagnostics`. This is the main behaviour difference from
   * `getFileFacts`.
   *
   * **Limitation:** same `PluginReducers::empty()` constraint as
   * `getFileFacts` — plugin-contributed reducers are not active.
   */
  getGraph(extras?: string[]): FileFactsEntry[];
}

const { platform, arch } = process;

/** Maps Node.js platform/arch to the platform-specific npm package suffix and .node filename. */
function platformInfo(): { packageSuffix: string; nodeFile: string } | null {
  const key = `${platform}-${arch}`;
  const map: Record<string, { packageSuffix: string; nodeFile: string }> = {
    "darwin-arm64": { packageSuffix: "darwin-arm64", nodeFile: "soll-native.darwin-arm64.node" },
    "linux-x64": { packageSuffix: "linux-x64-gnu", nodeFile: "soll-native.linux-x64-gnu.node" },
    "linux-arm64": {
      packageSuffix: "linux-arm64-gnu",
      nodeFile: "soll-native.linux-arm64-gnu.node",
    },
    "win32-x64": { packageSuffix: "win32-x64-msvc", nodeFile: "soll-native.win32-x64-msvc.node" },
  };
  return map[key] ?? null;
}

/**
 * Package root — handles both source layout (src/index.ts) and published layout (index.js at root).
 * In development, __dirname is crates/napi/src/; in published package, __dirname is the root.
 */
const packageRoot = existsSync(join(__dirname, "package.json"))
  ? __dirname
  : resolve(__dirname, "..");

/** Workspace root is 2 directories up from crates/napi/. */
const workspaceRoot = resolve(packageRoot, "..", "..");

const info = platformInfo();

let nativeBinding: NativeBindings | null = null;
const errors: string[] = [];

// 1. Try platform-specific npm optional dependency via Node's module resolution.
//    This handles hoisting correctly — npm may place the package at any ancestor node_modules/.
if (info) {
  const platformPkg = `@marginallyuseful/soll-native-${info.packageSuffix}`;
  try {
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    nativeBinding = require(platformPkg) as NativeBindings;
  } catch (err) {
    errors.push(`  ${platformPkg}: ${(err as Error).message}`);
  }
}

// 2. Fallback: file-based candidates for development and local builds.
if (!nativeBinding) {
  const candidates: string[] = [
    // Prebuilt alongside package root (placed by `node build.mjs` or CI artifact download)
    info ? join(packageRoot, info.nodeFile) : null,
    // Generic prebuilt name
    join(packageRoot, "soll-native.node"),
    // Raw cargo debug output (macOS dylib)
    join(workspaceRoot, "target", "debug", "libsoll_napi.dylib"),
    // Raw cargo debug output (Linux .so)
    join(workspaceRoot, "target", "debug", "libsoll_napi.so"),
    // Raw cargo debug output (Windows .dll)
    join(workspaceRoot, "target", "debug", "soll_napi.dll"),
    // Release builds
    join(workspaceRoot, "target", "release", "libsoll_napi.dylib"),
    join(workspaceRoot, "target", "release", "libsoll_napi.so"),
    join(workspaceRoot, "target", "release", "soll_napi.dll"),
  ].filter((c): c is string => c !== null);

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
}

if (!nativeBinding) {
  const errDetail = errors.length ? `\nErrors:\n${errors.join("\n")}` : "";
  throw new Error(
    `@marginallyuseful/soll-native: could not load the native binary.\n` +
      `No platform-specific package found and no local build available.\n\n` +
      `Build it first:\n  bun run --filter @marginallyuseful/soll-native build\n` +
      `(run from the workspace root)${errDetail}`,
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
export const Soll: new (options: GraphOptions) => SollInstance = nativeBinding.Soll;

/**
 * Returns the git repository root for a directory.
 *
 * Walks up from `dir` (or the current working directory when omitted)
 * to find the `.git` directory, then returns the canonicalized working
 * directory path. Throws if the starting directory is not inside a git
 * repository.
 */
export const getGitRoot: (dir?: string) => string = nativeBinding.getGitRoot;

/**
 * Returns all files changed since the merge-base with the default branch.
 *
 * Combines committed changes (since merge-base with main/master), uncommitted
 * changes (staged + unstaged), and untracked files. Returns absolute paths.
 *
 * When `baseBranch` is omitted, auto-detects the default branch (main or master).
 */
export const getChangedFiles: (root: string, baseBranch?: string) => string[] =
  nativeBinding.getChangedFiles;

export default nativeBinding;
