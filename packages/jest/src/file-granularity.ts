/**
 * File-granularity mode: scope Jest runs to affected test files.
 *
 * Pure logic module — no napi dependency. Tested independently so that
 * the pattern-building logic can be verified without a built native addon.
 */

/**
 * Builds a Jest `--testPathPattern` regex from a list of affected test file paths.
 *
 * Returns `'$^'` (a pattern that matches nothing) when the list is empty,
 * so Jest exits without running any tests.
 *
 * Special regex characters in paths (`.`, `(`, `)`, etc.) are escaped so
 * the pattern matches the literal path string.
 */
export function buildTestPathPattern(affectedTestFiles: string[]): string {
  if (affectedTestFiles.length === 0) {
    return "$^";
  }
  const escaped = affectedTestFiles.map(escapeRegex);
  return escaped.join("|");
}

/**
 * Escapes special regex characters in a string so it matches literally.
 */
function escapeRegex(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}
