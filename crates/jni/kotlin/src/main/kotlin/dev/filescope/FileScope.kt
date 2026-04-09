package dev.filescope

/**
 * JNI bridge to the FileScope native library.
 *
 * Provides static methods that delegate to the Rust `filescope-jni` crate
 * via JNI. The native library must be loaded before calling any methods
 * (see [loadNativeLibrary]).
 *
 * ## Usage
 *
 * ```kotlin
 * FileScope.loadNativeLibrary()
 * val graphJson = FileScope.buildGraph("/path/to/project", """["src/main.kt"]""")
 * val affectedJson = FileScope.getAffectedFiles("""["src/changed.kt"]""")
 * ```
 */
object FileScope {

    private var loaded = false

    /**
     * Loads the native FileScope library.
     *
     * Attempts to load `filescope_jni` from `java.library.path`. Call this
     * once before using any native methods. Subsequent calls are no-ops.
     *
     * @throws UnsatisfiedLinkError if the native library cannot be found
     */
    @JvmStatic
    fun loadNativeLibrary() {
        if (!loaded) {
            System.loadLibrary("filescope_jni")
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
     * @return JSON string with `{ affectedFiles: [{ path, annotations }] }`.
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
     * @return JSON string with `{ affectedTests: ["path1", "path2"] }`.
     */
    @JvmStatic
    external fun getAffectedTests(changedFilesJson: String, testFilesJson: String): String
}
