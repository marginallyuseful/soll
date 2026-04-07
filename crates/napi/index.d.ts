/**
 * TypeScript types for the @file-scopr/native napi-rs addon.
 *
 * These mirror the Rust types defined in crates/napi/src/conversions.rs
 * and the FileScope class in crates/napi/src/graph_api.rs.
 */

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

/**
 * Import graph engine for computing affected file sets.
 *
 * Construct with `new FileScope(options)` to parse files and build
 * the import graph, then call query methods to compute affected sets.
 *
 * Each instance is self-contained — no module-level state is shared.
 *
 * @example
 * ```ts
 * const scope = new FileScope({ root: '/repo', include: files });
 * console.log(scope.graph.edgeCount);
 * const affected = scope.getAffectedFiles(['src/utils.ts']);
 * ```
 */
export class FileScope {
  /** Builds the import graph from the provided options. */
  constructor(options: GraphOptions);

  /** Graph build statistics (file count, edge count, diagnostics). */
  readonly graph: GraphResult;

  /**
   * Rebuilds the import graph incrementally for the given changed files.
   *
   * Re-runs the facts pipeline scoped to changedFiles and updates the internal
   * graph state. Returns the new graph statistics. Call this in watch mode
   * whenever the filesystem changes, before calling getAffectedFiles().
   */
  rebuild(changedFiles: string[]): GraphResult;

  /** Returns all files transitively affected by changedFiles. */
  getAffectedFiles(changedFiles: string[]): AffectedResult;

  /** Returns all file paths in the graph. */
  getFiles(): string[];
}

/**
 * Returns the git repository root for a directory.
 *
 * Walks up from `dir` to find the `.git` directory, then returns the
 * canonicalized working directory path. Throws if `dir` is not inside
 * a git repository.
 */
export function getGitRoot(dir: string): string;

/**
 * Returns all files changed since the merge-base with the default branch.
 *
 * Combines committed changes (since merge-base with main/master), uncommitted
 * changes (staged + unstaged), and untracked files. Returns absolute paths.
 *
 * When `baseBranch` is omitted, auto-detects the default branch (main or master).
 */
export function getChangedFiles(root: string, baseBranch?: string): string[];
