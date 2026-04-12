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

const { join, resolve } = require("path");
const { existsSync } = require("fs");

const { platform, arch } = process;

/** Maps Node.js platform/arch to the expected .node filename. */
function platformFilename() {
  const key = `${platform}-${arch}`;
  const map = {
    "darwin-arm64": "soll-napi.darwin-arm64.node",
    "darwin-x64": "soll-napi.darwin-x64.node",
    "linux-x64": "soll-napi.linux-x64-gnu.node",
    "linux-arm64": "soll-napi.linux-arm64-gnu.node",
    "win32-x64": "soll-napi.win32-x64-msvc.node",
  };
  return map[key] || null;
}

/** Workspace root is 2 directories up from crates/napi/. */
const workspaceRoot = resolve(__dirname, "..", "..");

const filename = platformFilename();

const candidates = [
  // 1. Prebuilt alongside this file (placed by `node build.mjs`)
  filename ? join(__dirname, filename) : null,
  // 2. Generic prebuilt name
  join(__dirname, "soll-napi.node"),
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
].filter(Boolean);

let nativeBinding = null;
const errors = [];

for (const candidate of candidates) {
  if (!existsSync(candidate)) continue;
  try {
    nativeBinding = require(candidate);
    break;
  } catch (err) {
    errors.push(`  ${candidate}: ${err.message}`);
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

module.exports = nativeBinding;
