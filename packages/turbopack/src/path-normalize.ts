/**
 * Path normalization for Turbopack sourcemap sources.
 *
 * Turbopack sourcemaps use protocol-prefixed paths in their `sources[]` arrays.
 * This module strips the prefixes and filters out framework/runtime/vendor entries,
 * producing git-root-relative paths that match soll's path model.
 */

/** Prefix for user/project files in Turbopack sourcemaps. */
const PROJECT_PREFIX = "turbopack:///[project]/";

/** Virtual module suffix added by Next.js for RSC client component proxies. */
const PROXY_SUFFIX = "/__nextjs-internal-proxy.mjs";

/**
 * Normalizes a Turbopack sourcemap source entry to a git-root-relative path.
 * Returns null if the source should be discarded (framework, runtime, or virtual module).
 */
export function normalizeTurbopackSource(source: string): string | null {
  if (source.startsWith("?")) return null;
  if (!source.startsWith(PROJECT_PREFIX)) return null;

  let path = source.slice(PROJECT_PREFIX.length);
  if (!path) return null;

  if (path.endsWith(PROXY_SUFFIX)) {
    path = path.slice(0, -PROXY_SUFFIX.length);
  }

  return path;
}

/**
 * Returns true if the normalized path is a user source file.
 * Rejects paths inside node_modules directories.
 */
export function isUserSource(normalizedPath: string): boolean {
  return !normalizedPath.includes("node_modules/");
}
