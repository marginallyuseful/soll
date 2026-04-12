/**
 * Platform-aware loader for the soll-napi native addon.
 *
 * Resolution order:
 *   1. Prebuilt .node file co-located with this package (placed by build.mjs)
 *   2. Debug build output under <workspace-root>/target/debug/
 *   3. Release build output under <workspace-root>/target/release/
 *
 * If none are found, throws a descriptive error pointing to the build script.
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
/** Shape of the native addon exports loaded from the .node binary. */
interface NativeBindings {
    Soll: new (options: GraphOptions) => SollInstance;
    getGitRoot: (dir: string) => string;
    getChangedFiles: (root: string, baseBranch?: string) => string[];
}
/** Instance returned by `new Soll(options)`. */
interface SollInstance {
    readonly graph: GraphResult;
    rebuild(changedFiles: string[]): GraphResult;
    getAffectedFiles(changedFiles: string[]): AffectedResult;
    getFiles(): string[];
}
declare let nativeBinding: NativeBindings | null;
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
export declare const Soll: new (options: GraphOptions) => SollInstance;
/**
 * Returns the git repository root for a directory.
 *
 * Walks up from `dir` to find the `.git` directory, then returns the
 * canonicalized working directory path. Throws if `dir` is not inside
 * a git repository.
 */
export declare const getGitRoot: (dir: string) => string;
/**
 * Returns all files changed since the merge-base with the default branch.
 *
 * Combines committed changes (since merge-base with main/master), uncommitted
 * changes (staged + unstaged), and untracked files. Returns absolute paths.
 *
 * When `baseBranch` is omitted, auto-detects the default branch (main or master).
 */
export declare const getChangedFiles: (root: string, baseBranch?: string) => string[];
export default nativeBinding;
