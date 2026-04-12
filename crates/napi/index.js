"use strict";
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
Object.defineProperty(exports, "__esModule", { value: true });
exports.getChangedFiles = exports.getGitRoot = exports.Soll = void 0;
const path_1 = require("path");
const fs_1 = require("fs");
const { platform, arch } = process;
/** Maps Node.js platform/arch to the expected .node filename. */
function platformFilename() {
    const key = `${platform}-${arch}`;
    const map = {
        "darwin-arm64": "soll-napi.darwin-arm64.node",
        "linux-x64": "soll-napi.linux-x64-gnu.node",
        "linux-arm64": "soll-napi.linux-arm64-gnu.node",
        "win32-x64": "soll-napi.win32-x64-msvc.node",
    };
    return map[key] ?? null;
}
/** Workspace root is 2 directories up from crates/napi/. */
const workspaceRoot = (0, path_1.resolve)(__dirname, "..", "..");
const filename = platformFilename();
const candidates = [
    // 1. Prebuilt alongside this file (placed by `node build.mjs`)
    filename ? (0, path_1.join)(__dirname, filename) : null,
    // 2. Generic prebuilt name
    (0, path_1.join)(__dirname, "soll-napi.node"),
    // 3. Raw cargo debug output (macOS dylib)
    (0, path_1.join)(workspaceRoot, "target", "debug", "libsoll_napi.dylib"),
    // 4. Raw cargo debug output (Linux .so)
    (0, path_1.join)(workspaceRoot, "target", "debug", "libsoll_napi.so"),
    // 5. Raw cargo debug output (Windows .dll)
    (0, path_1.join)(workspaceRoot, "target", "debug", "soll_napi.dll"),
    // 6. Release builds
    (0, path_1.join)(workspaceRoot, "target", "release", "libsoll_napi.dylib"),
    (0, path_1.join)(workspaceRoot, "target", "release", "libsoll_napi.so"),
    (0, path_1.join)(workspaceRoot, "target", "release", "soll_napi.dll"),
].filter((c) => c !== null);
let nativeBinding = null;
const errors = [];
for (const candidate of candidates) {
    if (!(0, fs_1.existsSync)(candidate))
        continue;
    try {
        // eslint-disable-next-line @typescript-eslint/no-require-imports
        nativeBinding = require(candidate);
        break;
    }
    catch (err) {
        errors.push(`  ${candidate}: ${err.message}`);
    }
}
if (!nativeBinding) {
    const tried = candidates.map((c) => `  - ${c}`).join("\n");
    const errDetail = errors.length ? `\nErrors:\n${errors.join("\n")}` : "";
    throw new Error(`@marginallyuseful/soll-native: could not load the native binary.\n` +
        `Tried:\n${tried}\n\n` +
        `Build it first:\n  pnpm --filter @marginallyuseful/soll-native build\n` +
        `(run from the workspace root)${errDetail}`);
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
exports.Soll = nativeBinding.Soll;
/**
 * Returns the git repository root for a directory.
 *
 * Walks up from `dir` to find the `.git` directory, then returns the
 * canonicalized working directory path. Throws if `dir` is not inside
 * a git repository.
 */
exports.getGitRoot = nativeBinding.getGitRoot;
/**
 * Returns all files changed since the merge-base with the default branch.
 *
 * Combines committed changes (since merge-base with main/master), uncommitted
 * changes (staged + unstaged), and untracked files. Returns absolute paths.
 *
 * When `baseBranch` is omitted, auto-detects the default branch (main or master).
 */
exports.getChangedFiles = nativeBinding.getChangedFiles;
exports.default = nativeBinding;
