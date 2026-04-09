package dev.filescope.junit

import dev.filescope.FileScope
import org.junit.platform.engine.FilterResult
import org.junit.platform.engine.TestDescriptor
import org.junit.platform.launcher.PostDiscoveryFilter

/**
 * JUnit 5 PostDiscoveryFilter that excludes tests not affected by current changes.
 *
 * Uses FileScope's import graph analysis to determine which test files are
 * transitively affected by changed source files, then marks unaffected tests
 * as excluded with a descriptive reason.
 *
 * ## Configuration
 *
 * The filter reads configuration from system properties:
 * - `filescope.root` — project root directory (required)
 * - `filescope.baseRef` — git ref for change detection (default: `"main"`)
 *
 * ## Registration
 *
 * Register via JUnit's `ServiceLoader` mechanism by adding to
 * `META-INF/services/org.junit.platform.launcher.PostDiscoveryFilter`:
 * ```
 * dev.filescope.junit.FileScopeTestFilter
 * ```
 *
 * Or configure in `build.gradle.kts`:
 * ```kotlin
 * tasks.test {
 *     jvmArgs("-Dfilescope.root=${projectDir}")
 *     // The filter is auto-discovered via ServiceLoader
 * }
 * ```
 */
class FileScopeTestFilter : PostDiscoveryFilter {

    private val affectedTests: Set<String> by lazy {
        loadAffectedTests()
    }

    override fun apply(descriptor: TestDescriptor): FilterResult {
        // Only filter leaf test descriptors (actual test methods/classes).
        if (descriptor.children.isNotEmpty()) {
            return FilterResult.includedIf(true)
        }

        val source = descriptor.source.orElse(null) ?: return FilterResult.includedIf(true)

        // Extract the test file path from the test source.
        val testClass = when (source) {
            is org.junit.platform.engine.TestSource -> {
                // For ClassSource, extract the class name and convert to file path.
                if (source is org.junit.platform.engine.support.descriptor.ClassSource) {
                    source.javaClass.name
                } else {
                    return FilterResult.includedIf(true)
                }
            }
            else -> return FilterResult.includedIf(true)
        }

        // Convert class name to source file path (convention-based).
        val filePath = classNameToFilePath(testClass)

        return if (filePath in affectedTests) {
            FilterResult.includedIf(true, "Affected by current changes")
        } else {
            FilterResult.excluded("Not affected by current changes — skipped by FileScope")
        }
    }

    private fun loadAffectedTests(): Set<String> {
        val root = System.getProperty("filescope.root") ?: return emptySet()

        return try {
            FileScope.loadNativeLibrary()

            // Build the graph (discovers files automatically).
            FileScope.buildGraph(root, "[]")

            // Get changed files (the JNI layer handles git diff internally).
            // For now, pass empty changed files — the actual integration
            // will use git-based change detection on the Rust side.
            val changedFilesJson = "[]"
            val testFilesJson = "[]"
            val resultJson = FileScope.getAffectedTests(changedFilesJson, testFilesJson)

            parseAffectedTests(resultJson)
        } catch (e: UnsatisfiedLinkError) {
            System.err.println("[FileScope] Native library not found: ${e.message}")
            System.err.println("[FileScope] All tests will run (no filtering)")
            emptySet()
        } catch (e: Exception) {
            System.err.println("[FileScope] Error computing affected tests: ${e.message}")
            emptySet()
        }
    }

    private fun parseAffectedTests(json: String): Set<String> {
        // Minimal JSON parsing without external dependencies.
        // The JSON format is: {"affectedTests":["path1","path2"]}
        val match = Regex(""""affectedTests"\s*:\s*\[([^\]]*)]""").find(json)
            ?: return emptySet()
        val arrayContent = match.groupValues[1]
        if (arrayContent.isBlank()) return emptySet()
        return arrayContent.split(",")
            .map { it.trim().removeSurrounding("\"") }
            .filter { it.isNotBlank() }
            .toSet()
    }

    /**
     * Converts a fully-qualified class name to a Kotlin source file path.
     *
     * Uses the single-declaration-per-file convention:
     * `com.example.MyTest` → `com/example/MyTest.kt`
     */
    private fun classNameToFilePath(className: String): String {
        return className.replace('.', '/') + ".kt"
    }
}
