/**
 * PR prerelease tag emitted by the per-PR publish step in CI:
 * `0.0.0-pr.<number>.<short-sha>`. The regex is intentionally narrow
 * so stable releases (`0.0.1-...`, semver) never match.
 */
const PR_VERSION = /^0\.0\.0-pr\.(\d+)\.([0-9a-f]+)$/;

export interface ParsedVersion {
  prNumber: number;
  shortSha: string;
}

/**
 * Extract the PR number and short SHA from a PR-build version name,
 * or null if the version doesn't match the PR-build shape (e.g. a
 * stable release). Throws if the regex matched but the capture groups
 * are missing — a guard against future regex edits silently dropping
 * a capture and leaving downstream code reading `undefined`.
 */
export function parsePrVersion(versionName: string): ParsedVersion | null {
  const match = PR_VERSION.exec(versionName);
  if (!match) return null;
  const prNumberRaw = match[1];
  const shortSha = match[2];
  if (prNumberRaw === undefined || shortSha === undefined) {
    throw new Error(`PR_VERSION matched but capture groups missing in "${versionName}"`);
  }
  return { prNumber: Number(prNumberRaw), shortSha };
}
