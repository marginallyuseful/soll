/**
 * OSS test harness — clone manager and utilities.
 *
 * Mirrors the Rust crates/integration-tests/src/harness.rs pattern,
 * translated to TypeScript for the Jest adapter OSS test suite.
 *
 * Repos are cloned once to a local cache directory (packages/jest/tests/.oss-cache/)
 * and reused across test runs.  Tests that need a network clone are skipped
 * automatically when the FILESCOPE_OSS environment variable is not set, so
 * the standard unit-test run stays fast and offline.
 */

import * as fs from "fs";
import * as path from "path";
import { execSync } from "child_process";

/**
 * Absolute path to the directory where OSS repo clones are cached.
 * Kept outside src/ so it is gitignored and not included in the Jest config.
 */
export const OSS_CACHE_DIR: string = path.resolve(
  __dirname,
  "..",
  "..",
  "..",
  "..",
  "tests",
  ".oss-cache"
);

/**
 * Returns the cached clone root for a named repo, or null if not cloned yet.
 */
function cachePathFor(name: string): string {
  return path.join(OSS_CACHE_DIR, name);
}

/**
 * Manages blobless git clones of OSS repos for integration testing.
 *
 * Usage:
 *   const root = await CloneManager.ensure('swr', 'https://...', 'abc123')
 *   // root is now an absolute path to the cloned repo
 */
export class CloneManager {
  /**
   * Returns true if a cached clone exists for `name`.
   * Does not validate the clone's integrity.
   */
  static isAvailable(name: string): boolean {
    if (!name) return false;
    const p = cachePathFor(name);
    return fs.existsSync(p) && fs.existsSync(path.join(p, ".git"));
  }

  /**
   * Ensures a clone of the repo at `url` is available in the cache.
   *
   * - If already cloned: reuses the existing clone, then checks out `commit`.
   * - If not cloned: performs a blobless clone (--filter=blob:none) for speed.
   *
   * Returns the absolute path to the clone root.
   *
   * @param name   Short identifier used as the directory name in the cache.
   * @param url    HTTPS URL of the git repository.
   * @param commit Branch name or commit SHA to check out.
   */
  static async ensure(name: string, url: string, commit: string): Promise<string> {
    const cloneRoot = cachePathFor(name);

    if (!CloneManager.isAvailable(name)) {
      fs.mkdirSync(OSS_CACHE_DIR, { recursive: true });
      console.log(`[OSS] Cloning ${url} → ${cloneRoot} (blobless)...`);
      execSync(
        `git clone --filter=blob:none --single-branch --depth=1 ${url} ${cloneRoot}`,
        { stdio: "pipe" }
      );
    }

    // Check out the pinned commit/branch.
    execSync(`git checkout ${commit}`, {
      cwd: cloneRoot,
      stdio: "pipe",
    });

    return cloneRoot;
  }
}

/**
 * Returns true if the compiled napi binary exists and can be loaded.
 *
 * OSS scenario tests call this in beforeAll and skip the entire suite
 * when the binary is absent, so developers who haven't run build-native.sh
 * get a clear skip message rather than a cryptic error.
 */
export function buildNativeAvailable(): boolean {
  try {
    // Load via the local src/native.ts loader, which looks for
    // packages/jest/native/filescope.*.node built by scripts/build-native.sh.
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    require("../../native");
    return true;
  } catch {
    return false;
  }
}

/**
 * Returns true if the OSS test environment is enabled.
 * Tests that clone repos are skipped unless FILESCOPE_OSS=1 is set.
 */
export function ossEnabled(): boolean {
  return process.env["FILESCOPE_OSS"] === "1";
}

/**
 * Glob-walks a directory and returns all .ts / .tsx files,
 * excluding node_modules, dist, and .git.
 *
 * Used by scenario tests to build the `include` list for getAffectedTests().
 */
export function collectTypeScriptFiles(root: string): string[] {
  const results: string[] = [];
  collectRecursive(root, root, results);
  return results;
}

function collectRecursive(root: string, dir: string, out: string[]): void {
  let entries: fs.Dirent[];
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (["node_modules", "dist", ".git", "build", "coverage"].includes(entry.name)) {
        continue;
      }
      collectRecursive(root, fullPath, out);
    } else if (entry.isFile()) {
      if (
        (entry.name.endsWith(".ts") || entry.name.endsWith(".tsx")) &&
        !entry.name.endsWith(".d.ts")
      ) {
        out.push(fullPath);
      }
    }
  }
}
