/**
 * TypeScript types for the @file-scopr/native napi-rs addon.
 *
 * These mirror the Rust types defined in crates/napi/src/conversions.rs.
 * All paths are absolute unless otherwise noted.
 */

/** Options for building the import graph from a set of source files. */
export interface GraphOptions {
  /** Workspace root directory (absolute path). */
  root: string;
  /**
   * Explicit list of file paths to include in the graph.
   * Typically the output of discoverSourceFiles() or a glob expansion.
   */
  include: string[];
  /**
   * Optional glob pattern for identifying test files.
   * When absent, the Rust layer uses its default heuristic (*.test.ts etc.).
   */
  testPattern?: string;
}

/** A file node in the affected set. */
export interface AffectedFile {
  /** Absolute path to the file. */
  path: string;
  /** Whether this file is classified as a test file. */
  isTestFile: boolean;
}

/**
 * A specific test case affected by a change, at symbol granularity.
 * Only returned by getAffectedTestCases().
 */
export interface AffectedTestCase {
  /** Absolute path to the test file containing this test case. */
  filePath: string;
  /** The test name string (argument to it() / test()). */
  testName: string;
  /** Kind of test block: 'describe' | 'it' | 'test'. */
  kind: string;
  /** Symbol names from the changed files that this test case uses. */
  affectedSymbols: string[];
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
  /** Number of file nodes classified as test files. */
  testFileCount: number;
  /** Any diagnostics collected during parsing and resolution. */
  diagnostics: Diagnostic[];
}

/**
 * Result of an affected-set computation.
 * Returned by getAffectedFiles() and getAffectedTests().
 */
export interface AffectedResult {
  /**
   * All files transitively affected by the changed files,
   * including both source files and test files.
   */
  affectedFiles: AffectedFile[];
  /** Only the test files in the affected set. */
  affectedTestFiles: AffectedFile[];
  /** Any diagnostics collected during the computation. */
  diagnostics: Diagnostic[];
}

/**
 * Parses all files in options.include, builds the import graph, and stores
 * it in module-level state for subsequent getAffected* calls.
 *
 * Must be called before any getAffected* function.
 */
export function buildGraph(options: GraphOptions): GraphResult;

/**
 * Returns all files (source + test) transitively affected by changedFiles.
 * Requires a prior buildGraph() call.
 */
export function getAffectedFiles(changedFiles: string[]): AffectedResult;

/**
 * Returns only the test files transitively affected by changedFiles.
 * Requires a prior buildGraph() call.
 */
export function getAffectedTests(changedFiles: string[]): AffectedResult;

/**
 * Returns affected test cases at symbol granularity.
 * Each entry describes a specific test case (it() / test() call) and the
 * symbols from changedFiles that it uses.
 * Requires a prior buildGraph() call.
 */
export function getAffectedTestCases(
  changedFiles: string[]
): AffectedTestCase[];
