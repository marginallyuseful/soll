package dev.marginallyuseful.soll

/**
 * JNI bridge to the Soll native library.
 *
 * Provides static methods that delegate to the Rust `soll-jni` crate
 * via JNI. The native library must be loaded before calling any methods
 * (see [loadNativeLibrary]).
 *
 * ## Usage
 *
 * ```kotlin
 * Soll.loadNativeLibrary()
 * val graphJson = Soll.buildGraph("/path/to/project", """["src/main.kt"]""")
 * val affectedJson = Soll.getAffectedFiles("""["src/changed.kt"]""")
 * ```
 */
object Soll {

    private var loaded = false

    /**
     * Loads the native Soll library.
     *
     * Attempts to load `soll_jni` from `java.library.path`. Call this
     * once before using any native methods. Subsequent calls are no-ops.
     *
     * @throws UnsatisfiedLinkError if the native library cannot be found
     */
    @JvmStatic
    fun loadNativeLibrary() {
        if (!loaded) {
            System.loadLibrary("soll_jni")
            loaded = true
        }
    }

    /**
     * Builds the import graph for the given project root.
     *
     * @param root Absolute path to the project root directory.
     * @param filesJson JSON array of file paths to include (e.g. `["src/Main.kt"]`).
     * @return JSON string with `{ fileCount, edgeCount, diagnostics }`.
     */
    @JvmStatic
    external fun buildGraph(root: String, filesJson: String): String

    /**
     * Returns all files transitively affected by the given changed files.
     *
     * Must be called after [buildGraph].
     *
     * @param changedFilesJson JSON array of changed file paths (root-relative).
     * @return JSON string with `{ affectedFiles: [{ path, annotations }], bazelChanges: [{ path, kind, package }] }`.
     */
    @JvmStatic
    external fun getAffectedFiles(changedFilesJson: String): String

    /**
     * Returns test files that are in the affected set.
     *
     * Must be called after [buildGraph].
     *
     * @param changedFilesJson JSON array of changed file paths (root-relative).
     * @param testFilesJson JSON array of test file paths to intersect with.
     * @return JSON string with `{ affectedTests: ["path1", "path2"], bazelChanges: [...] }`.
     *   The selection uses the `test` task. A changed Bazel file selects no test, and
     *   `bazelChanges` lists it as `{ path, kind, package }`.
     */
    @JvmStatic
    external fun getAffectedTests(changedFilesJson: String, testFilesJson: String): String

    @JvmStatic
    external fun getAffectedFilesForTask(changedFilesJson: String, task: String): String

    /**
     * Returns test files that are in the affected set, like [getAffectedTests].
     *
     * @param task Must be `test`. Any other task returns a JSON object with an `error` field.
     */
    @JvmStatic
    external fun getAffectedTestsForTask(
        changedFilesJson: String,
        testFilesJson: String,
        task: String,
    ): String
}
