import { Octokit } from "@octokit/rest";
import { retry } from "@octokit/plugin-retry";
import { throttling } from "@octokit/plugin-throttling";

/**
 * Octokit composed with retry + throttling plugins. The retry plugin
 * handles 5xx and network errors with exponential backoff; the
 * throttling plugin honours the GitHub API's primary and secondary
 * rate limits via the `onRateLimit` / `onSecondaryRateLimit` callbacks
 * configured by the caller.
 */
export const ResilientOctokit = Octokit.plugin(retry, throttling);

export type Client = InstanceType<typeof ResilientOctokit>;

/**
 * Recognise the GitHub API's "not found" response regardless of which
 * method threw. Octokit raises an Error with a numeric `status` field;
 * use a runtime `'status' in error` guard so a future change to the
 * error shape doesn't silently break this branch.
 */
export function isNotFound(error: unknown): boolean {
  if (typeof error !== "object" || error === null) return false;
  const status = "status" in error ? (error as { status?: unknown }).status : null;
  return status === 404;
}

export async function listPackages(octokit: Client, owner: string): Promise<{ name: string }[]> {
  return octokit.paginate(octokit.rest.packages.listPackagesForOrganization, {
    org: owner,
    package_type: "npm",
    per_page: 100,
  });
}

export async function listPackageVersions(
  octokit: Client,
  owner: string,
  packageName: string,
): Promise<{ id: number; name: string }[]> {
  return octokit.paginate(octokit.rest.packages.getAllPackageVersionsForPackageOwnedByOrg, {
    org: owner,
    package_type: "npm",
    package_name: packageName,
    per_page: 100,
  });
}

export async function deleteVersion(
  octokit: Client,
  owner: string,
  packageName: string,
  versionId: number,
): Promise<void> {
  try {
    await octokit.rest.packages.deletePackageVersionForOrg({
      org: owner,
      package_type: "npm",
      package_name: packageName,
      package_version_id: versionId,
    });
  } catch (error) {
    // 404 means it's already gone — idempotent retry.
    if (isNotFound(error)) return;
    throw error;
  }
}

export async function fetchPullRequest(
  octokit: Client,
  owner: string,
  repo: string,
  prNumber: number,
): Promise<{ state: "open" | "closed"; headSha: string } | null> {
  try {
    const { data } = await octokit.rest.pulls.get({ owner, repo, pull_number: prNumber });
    return { state: data.state as "open" | "closed", headSha: data.head.sha };
  } catch (error) {
    if (isNotFound(error)) return null;
    throw error;
  }
}

export async function fetchRecentCommits(
  octokit: Client,
  owner: string,
  repo: string,
  headSha: string,
  count: number,
): Promise<string[]> {
  try {
    const { data } = await octokit.rest.repos.listCommits({
      owner,
      repo,
      sha: headSha,
      per_page: count,
    });
    return data.map((c) => c.sha);
  } catch (error) {
    if (isNotFound(error)) return [];
    throw error;
  }
}
