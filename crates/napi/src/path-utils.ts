/**
 * Path normalization utilities for bundler plugins.
 *
 * Converts bundler module paths (absolute paths, protocol-prefixed paths,
 * query-string-decorated paths) into git-root-relative paths with forward
 * slashes, consistent with soll's path model.
 *
 * Used by @marginallyuseful/soll-webpack, @marginallyuseful/soll-vite,
 * and @marginallyuseful/soll-turbopack.
 */

/**
 * Converts an absolute path to a git-root-relative path with forward slashes.
 * Returns null if the path is outside the git root.
 */
export function toGitRelative(absolutePath: string, gitRoot: string): string | null {
  const normalized = absolutePath.split("\\").join("/");
  const normalizedRoot = gitRoot.split("\\").join("/");
  if (!normalized.startsWith(normalizedRoot + "/") && normalized !== normalizedRoot) {
    return null;
  }
  return normalized.slice(normalizedRoot.length + 1);
}

/**
 * Returns true if the path is inside the git root and not in node_modules.
 */
export function isInsideRoot(absolutePath: string, gitRoot: string): boolean {
  const rel = toGitRelative(absolutePath, gitRoot);
  if (rel === null) return false;
  if (rel.includes("node_modules/")) return false;
  return true;
}

/**
 * Returns true if the normalized path is a user source file (not in node_modules).
 */
export function isUserSource(normalizedPath: string): boolean {
  return !normalizedPath.includes("node_modules/");
}

/**
 * Strips the query string from a module resource path.
 *
 * Webpack loaders append query strings to module paths (e.g.,
 * `src/App.tsx?type=style`). These must be removed before path normalization.
 */
export function stripQuery(resource: string): string {
  const idx = resource.indexOf("?");
  return idx === -1 ? resource : resource.slice(0, idx);
}
