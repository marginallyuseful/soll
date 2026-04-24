/**
 * OSS test harness -- clone manager and utilities for Playwright adapter tests.
 *
 * Repos are cloned once to a shared cache directory (packages/tests/.oss-cache/)
 * and reused across test runs.  Tests that need a network clone are skipped
 * automatically when the SOLL_OSS environment variable is not set, so
 * the standard unit-test run stays fast and offline.
 */

import * as fs from "fs";
import * as path from "path";
import { execSync } from "child_process";

/**
 * Absolute path to the directory where OSS repo clones are cached.
 *
 * Shared with the vitest adapter OSS tests so both packages reuse
 * the same clones.  This path is gitignored via the root .gitignore
 * entry `packages/tests/.oss-cache/`.
 */
export const OSS_CACHE_DIR: string = path.resolve(
  __dirname,
  "..",
  "..",
  "..",
  "..",
  "tests",
  ".oss-cache",
);

/**
 * Returns the cached clone root for a named repo.
 */
function cachePathFor(name: string): string {
  return path.join(OSS_CACHE_DIR, name);
}

/**
 * Manages blobless git clones of OSS repos for integration testing.
 *
 * Usage:
 *   const root = await CloneManager.ensure('vite', 'https://...', 'main')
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
   */
  static async ensure(name: string, url: string, commit: string): Promise<string> {
    const cloneRoot = cachePathFor(name);

    if (!CloneManager.isAvailable(name)) {
      fs.mkdirSync(OSS_CACHE_DIR, { recursive: true });
      console.log(`[OSS] Cloning ${url} → ${cloneRoot} (blobless)...`);
      execSync(`git clone --filter=blob:none --single-branch --depth=1 ${url} ${cloneRoot}`, {
        stdio: "pipe",
      });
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
 * when the binary is absent, so developers who haven't run
 * `bun run --filter @marginallyuseful/soll-native build` get a clear skip message
 * rather than a cryptic error.
 */
let _nativeAvailable: boolean | null = null;

/**
 * Asynchronously probes whether the native binary can be loaded.
 * Must be called once (in a top-level beforeAll) before `buildNativeAvailable()`.
 */
export async function probeBuildNative(): Promise<boolean> {
  if (_nativeAvailable !== null) return _nativeAvailable;
  try {
    await import("-/crates/napi/src/index.ts");
    _nativeAvailable = true;
  } catch {
    _nativeAvailable = false;
  }
  return _nativeAvailable;
}

/** Returns the cached native-availability result. */
export function buildNativeAvailable(): boolean {
  if (_nativeAvailable === null) {
    throw new Error("Call probeBuildNative() in beforeAll before checking buildNativeAvailable()");
  }
  return _nativeAvailable;
}

/**
 * Returns true if the OSS test environment is enabled.
 * Tests that clone repos are skipped unless SOLL_OSS=1 is set.
 */
export function ossEnabled(): boolean {
  return process.env["SOLL_OSS"] === "1";
}

/**
 * Glob-walks a directory and returns all .ts / .tsx files,
 * excluding node_modules, dist, .git, and build directories.
 */
export function collectTypeScriptFiles(root: string): string[] {
  const results: string[] = [];
  collectRecursive(root, results);
  return results;
}

function collectRecursive(dir: string, out: string[]): void {
  let entries: fs.Dirent[];
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (["node_modules", "dist", ".git", "build", "coverage", ".output"].includes(entry.name)) {
        continue;
      }
      collectRecursive(fullPath, out);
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

/** Pattern matching e2e / Playwright test files. */
const E2E_TEST_PATTERN = /\.(spec|test)\.[jt]sx?$/;

/** Directories that typically contain e2e tests rather than unit tests. */
const E2E_DIRS = ["e2e", "__tests__", "tests", "playwright", "test"];

/**
 * Identifies likely e2e test files from a list of all files.
 *
 * E2e test files match the spec/test extension pattern AND live inside
 * a directory associated with e2e testing (e2e/, __tests__/, tests/, playwright/).
 */
export function identifyE2eTestFiles(allFiles: string[], repoRoot: string): string[] {
  return allFiles.filter((f) => {
    if (!E2E_TEST_PATTERN.test(f)) return false;
    const rel = path.relative(repoRoot, f);
    const parts = rel.split(path.sep);
    return parts.some((p) => E2E_DIRS.includes(p));
  });
}

/**
 * Identifies likely source files (non-test, non-config TypeScript files
 * inside src/, lib/, app/, components/, or similar directories).
 */
export function identifySourceFiles(allFiles: string[], repoRoot: string): string[] {
  const SOURCE_DIRS = ["src", "lib", "app", "components", "composables", "pages", "playground"];
  return allFiles.filter((f) => {
    if (E2E_TEST_PATTERN.test(f)) return false;
    const rel = path.relative(repoRoot, f);
    // Skip config files at root level.
    if (!rel.includes(path.sep)) return false;
    const parts = rel.split(path.sep);
    return parts.some((p) => SOURCE_DIRS.includes(p));
  });
}

/**
 * Converts an absolute file path to a git-root-relative path with forward slashes.
 *
 * This matches the path format used by the Soll NAPI bindings.
 */
export function toGitRelative(absPath: string, repoRoot: string): string {
  return path.relative(repoRoot, absPath).split(path.sep).join("/");
}
