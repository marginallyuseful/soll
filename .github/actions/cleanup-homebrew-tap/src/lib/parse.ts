/**
 * Parse a preview-tap formula file name (without `.rb`) into the PR
 * number it belongs to. The format is `<prefix><N>`, e.g. `soll-pr-123`.
 */
export function parseFormulaName(name: string, prefix: string): { prNumber: number } | null {
  if (!name.startsWith(prefix)) return null;
  const rest = name.slice(prefix.length);
  if (!/^\d+$/.test(rest)) return null;
  return { prNumber: Number(rest) };
}

/**
 * Parse a preview-tap release tag into its PR number and short SHA.
 * The format is `<prefix><N>-<sha>`, e.g. `pr-123-deadbeef`. Tags
 * without a SHA suffix (or whose suffix is non-hex) are rejected so a
 * stable release accidentally co-located on the tap repo never
 * matches.
 */
export function parseReleaseTag(
  tag: string,
  prefix: string,
): { prNumber: number; shortSha: string } | null {
  if (!tag.startsWith(prefix)) return null;
  const rest = tag.slice(prefix.length);
  const match = /^(\d+)-([0-9a-f]{4,40})$/.exec(rest);
  if (!match) return null;
  return { prNumber: Number(match[1]), shortSha: match[2]! };
}
