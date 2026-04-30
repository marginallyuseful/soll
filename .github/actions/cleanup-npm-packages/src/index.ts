import * as core from "@actions/core";
import { Octokit } from "@octokit/rest";
import { retry } from "@octokit/plugin-retry";
import { throttling } from "@octokit/plugin-throttling";

/**
 * Octokit composed with retry + throttling plugins. The retry plugin
 * handles 5xx and network errors with exponential backoff; the
 * throttling plugin honours the GitHub API's primary and secondary
 * rate limits via the `onRateLimit` / `onSecondaryRateLimit` callbacks
 * configured below.
 */
const ResilientOctokit = Octokit.plugin(retry, throttling);

/**
 * Owner kind for the GitHub Packages REST API. Determines which path
 * prefix (`/orgs/...` vs `/users/...`) we hit. Validated at runtime so
 * a mistyped input fails fast instead of silently 404ing later.
 */
type OwnerType = "orgs" | "users";

function parseOwnerType(value: string): OwnerType {
  if (value === "orgs" || value === "users") return value;
  throw new Error(`owner-type must be "orgs" or "users", got "${value}"`);
}

/**
 * PR prerelease tag emitted by the per-PR publish step in CI:
 * `0.0.0-pr.<number>.<short-sha>`. The regex is intentionally narrow
 * so stable releases (`0.0.1-...`, semver) never match.
 */
const PR_VERSION = /^0\.0\.0-pr\.(\d+)\.([0-9a-f]+)$/;

interface ParsedVersion {
  prNumber: number;
  shortSha: string;
}

function parsePrVersion(versionName: string): ParsedVersion | null {
  const match = PR_VERSION.exec(versionName);
  if (!match) return null;
  return { prNumber: Number(match[1]), shortSha: match[2]! };
}

interface PackageVersionRef {
  packageName: string;
  versionId: number;
  versionName: string;
  prNumber: number;
  shortSha: string;
}

type DeleteReason = "pr-closed" | "stale-commit";

interface PendingDeletion extends PackageVersionRef {
  reason: DeleteReason;
}

type Client = InstanceType<typeof ResilientOctokit>;

/**
 * Run a worker function over `items` with at most `limit` running in
 * parallel. Errors propagate after in-flight work drains.
 *
 * Used to bound the number of simultaneous DELETE requests; without
 * this, a thousand-version cleanup would fan out a thousand-way
 * concurrent burst that the API throttles aggressively.
 */
async function runWithConcurrency<T>(
  items: T[],
  limit: number,
  worker: (item: T, index: number) => Promise<void>,
): Promise<void> {
  let cursor = 0;
  const failures: unknown[] = [];
  const runners = Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (true) {
      const index = cursor++;
      if (index >= items.length) return;
      try {
        await worker(items[index]!, index);
      } catch (error) {
        failures.push(error);
      }
    }
  });
  await Promise.all(runners);
  if (failures.length > 0) {
    throw failures[0];
  }
}

function isNotFound(error: unknown): boolean {
  return (
    typeof error === "object" && error !== null && (error as { status?: number }).status === 404
  );
}

async function listPackages(
  octokit: Client,
  ownerType: OwnerType,
  owner: string,
): Promise<{ name: string }[]> {
  return ownerType === "orgs"
    ? octokit.paginate(octokit.rest.packages.listPackagesForOrganization, {
        org: owner,
        package_type: "npm",
        per_page: 100,
      })
    : octokit.paginate(octokit.rest.packages.listPackagesForUser, {
        username: owner,
        package_type: "npm",
        per_page: 100,
      });
}

async function listPackageVersions(
  octokit: Client,
  ownerType: OwnerType,
  owner: string,
  packageName: string,
): Promise<{ id: number; name: string }[]> {
  return ownerType === "orgs"
    ? octokit.paginate(octokit.rest.packages.getAllPackageVersionsForPackageOwnedByOrg, {
        org: owner,
        package_type: "npm",
        package_name: packageName,
        per_page: 100,
      })
    : octokit.paginate(octokit.rest.packages.getAllPackageVersionsForPackageOwnedByUser, {
        username: owner,
        package_type: "npm",
        package_name: packageName,
        per_page: 100,
      });
}

async function deleteVersion(
  octokit: Client,
  ownerType: OwnerType,
  owner: string,
  packageName: string,
  versionId: number,
): Promise<void> {
  try {
    if (ownerType === "orgs") {
      await octokit.rest.packages.deletePackageVersionForOrg({
        org: owner,
        package_type: "npm",
        package_name: packageName,
        package_version_id: versionId,
      });
    } else {
      await octokit.rest.packages.deletePackageVersionForUser({
        username: owner,
        package_type: "npm",
        package_name: packageName,
        package_version_id: versionId,
      });
    }
  } catch (error) {
    // 404 means it's already gone — idempotent retry.
    if (isNotFound(error)) return;
    throw error;
  }
}

async function fetchPullRequest(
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

async function fetchRecentCommits(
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

async function run(): Promise<void> {
  const dryRun = core.getBooleanInput("dry-run");
  const owner = core.getInput("owner", { required: true });
  const ownerType = parseOwnerType(core.getInput("owner-type") || "orgs");
  const repo = core.getInput("repo", { required: true });
  const packagePrefix = core.getInput("package-prefix") || "";
  const keepRecent = Number(core.getInput("keep-recent-commits") || "3");
  const concurrency = Number(core.getInput("concurrency") || "5");
  const token = core.getInput("token", { required: true });

  if (!Number.isInteger(keepRecent) || keepRecent < 1) {
    throw new Error(`keep-recent-commits must be a positive integer, got "${keepRecent}"`);
  }
  if (!Number.isInteger(concurrency) || concurrency < 1) {
    throw new Error(`concurrency must be a positive integer, got "${concurrency}"`);
  }

  const octokit = new ResilientOctokit({
    auth: token,
    throttle: {
      onRateLimit: (retryAfter, options, _octokit, retryCount) => {
        core.warning(
          `Primary rate limit on ${options.method} ${options.url}; retry ${retryCount} after ${retryAfter}s`,
        );
        return retryCount < 3;
      },
      onSecondaryRateLimit: (retryAfter, options) => {
        core.warning(
          `Secondary rate limit on ${options.method} ${options.url}; retry after ${retryAfter}s`,
        );
        return true;
      },
    },
  });

  // ── 1. List packages ───────────────────────────────────────────────
  core.info(`Listing npm packages owned by ${ownerType}/${owner}…`);
  const allPackages = await listPackages(octokit, ownerType, owner);
  const packages = allPackages.filter((p) => p.name.startsWith(packagePrefix));
  if (packages.length === 0) {
    core.info(`No packages matching prefix "${packagePrefix}" found.`);
    return;
  }
  core.info(
    `Found ${packages.length} matching package(s): ${packages.map((p) => p.name).join(", ")}`,
  );

  // ── 2. List versions, parse PR builds, dedupe ───────────────────────
  const seen = new Set<string>();
  const parsed: PackageVersionRef[] = [];
  for (const pkg of packages) {
    const versions = await listPackageVersions(octokit, ownerType, owner, pkg.name);
    for (const version of versions) {
      const info = parsePrVersion(version.name);
      if (info === null) continue;
      const key = `${pkg.name}:${version.id}`;
      if (seen.has(key)) continue;
      seen.add(key);
      parsed.push({
        packageName: pkg.name,
        versionId: version.id,
        versionName: version.name,
        prNumber: info.prNumber,
        shortSha: info.shortSha,
      });
    }
  }
  if (parsed.length === 0) {
    core.info("No PR-prerelease versions found.");
    return;
  }
  const uniquePrs = [...new Set(parsed.map((p) => p.prNumber))].sort((a, b) => a - b);
  core.info(`Found ${parsed.length} PR-prerelease version(s) across ${uniquePrs.length} PR(s).`);

  // ── 3. Resolve PR state and per-PR keep set ─────────────────────────
  type PrInfo = { state: "open" | "closed"; headSha: string } | null;
  const prInfo = new Map<number, PrInfo>();
  const keepShasByPr = new Map<number, Set<string>>();
  for (const prNumber of uniquePrs) {
    const info = await fetchPullRequest(octokit, owner, repo, prNumber);
    prInfo.set(prNumber, info);
    if (info?.state === "open") {
      const recent = await fetchRecentCommits(octokit, owner, repo, info.headSha, keepRecent);
      keepShasByPr.set(prNumber, new Set(recent.map((sha) => sha.slice(0, 8))));
    }
  }

  // ── 4. Decide deletions ────────────────────────────────────────────
  const pending: PendingDeletion[] = [];
  const skipped: PackageVersionRef[] = [];
  let keptForOpenPr = 0;
  for (const item of parsed) {
    const info = prInfo.get(item.prNumber);
    if (info == null) {
      skipped.push(item);
      continue;
    }
    if (info.state === "closed") {
      pending.push({ ...item, reason: "pr-closed" });
      continue;
    }
    const keepShas = keepShasByPr.get(item.prNumber);
    if (keepShas && keepShas.has(item.shortSha)) {
      keptForOpenPr++;
      continue;
    }
    pending.push({ ...item, reason: "stale-commit" });
  }

  // ── 5. Log plan, then delete with bounded concurrency ──────────────
  for (const item of pending) {
    const reasonText =
      item.reason === "pr-closed"
        ? `PR #${item.prNumber} closed`
        : `PR #${item.prNumber} open, commit ${item.shortSha} older than HEAD~${keepRecent - 1} of head`;
    core.info(
      `  ${dryRun ? "would delete" : "delete"}: ${item.packageName}@${item.versionName} (${reasonText})`,
    );
  }
  for (const item of skipped) {
    core.info(`  skip (PR #${item.prNumber} not found): ${item.packageName}@${item.versionName}`);
  }

  if (!dryRun) {
    await runWithConcurrency(pending, concurrency, (item) =>
      deleteVersion(octokit, ownerType, owner, item.packageName, item.versionId),
    );
  }

  const closed = pending.filter((p) => p.reason === "pr-closed").length;
  const stale = pending.filter((p) => p.reason === "stale-commit").length;
  core.info(
    `Done: ${dryRun ? "would have deleted" : "deleted"} ${pending.length} ` +
      `(${closed} closed-PR, ${stale} stale-commit), ` +
      `kept ${keptForOpenPr} (open PR, within last ${keepRecent} commits of head), ` +
      `skipped ${skipped.length} (PR not found).`,
  );
}

run().catch((error: unknown) => {
  core.setFailed(error instanceof Error ? error.message : String(error));
});
