/**
 * URL filtering for the Playwright fixture.
 *
 * Determines which URLs are in-scope (belong to the app being tested)
 * and filters out HMR/infrastructure URLs from recording.
 */

/** Default HMR/infrastructure URL patterns to exclude from recording. */
export const DEFAULT_HMR_PATTERNS: RegExp[] = [
  /^\/@vite\//,
  /^\/@react-refresh/,
  /^\/@id\//,
  /^\/node_modules\//,
  /^\/_next\/data\//,
  /^\/_next\/image/,
  /^\/_next\/webpack-hmr/,
  /^\/__nextjs/,
  /hot-update/,
  /^\/favicon\.ico$/,
];

/** Returns true if the URL belongs to an in-scope origin. */
export function isInScope(url: string, inScopeOrigins: Set<string>): boolean {
  const parsed = new URL(url);
  if (
    parsed.hostname === "localhost" ||
    parsed.hostname === "127.0.0.1" ||
    parsed.hostname === "[::1]"
  ) {
    return true;
  }
  return inScopeOrigins.has(parsed.origin);
}

/** Returns true if the URL path matches an HMR/infrastructure pattern. */
export function isHmrUrl(urlPath: string, patterns: RegExp[]): boolean {
  return patterns.some((p) => p.test(urlPath));
}

/** Strips origin from a URL, returning just the path. */
export function stripOrigin(url: string): string {
  return new URL(url).pathname;
}
