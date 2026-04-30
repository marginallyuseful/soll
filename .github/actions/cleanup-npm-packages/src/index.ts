import * as core from "@actions/core";
import pLimit from "p-limit";
import { readInputs } from "./lib/inputs";
import { parsePrVersion } from "./lib/parse";
import { ResilientOctokit, type Client, isNotFound } from "./lib/octokit";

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

async function run(): Promise<void> {
  const inputs = readInputs();

  const octokit: Client = new ResilientOctokit({
    auth: inputs.token,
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
  core.info(`Listing npm packages owned by orgs/${inputs.owner}…`);
  const allPackages = await octokit.paginate(octokit.rest.packages.listPackagesForOrganization, {
    org: inputs.owner,
    package_type: "npm",
    per_page: 100,
  });
  const packages = allPackages.filter((p) => p.name.startsWith(inputs.packagePrefix));
  if (packages.length === 0) {
    core.info(`No packages matching prefix "${inputs.packagePrefix}" found.`);
    return;
  }
  core.info(
    `Found ${packages.length} matching package(s): ${packages.map((p) => p.name).join(", ")}`,
  );

  // ── 2. List versions, parse PR builds, dedupe ───────────────────────
  const seen = new Set<string>();
  const parsed: PackageVersionRef[] = [];
  for (const pkg of packages) {
    const versions = await octokit.paginate(
      octokit.rest.packages.getAllPackageVersionsForPackageOwnedByOrg,
      { org: inputs.owner, package_type: "npm", package_name: pkg.name, per_page: 100 },
    );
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
    let info: PrInfo;
    try {
      const { data } = await octokit.rest.pulls.get({
        owner: inputs.owner,
        repo: inputs.repo,
        pull_number: prNumber,
      });
      info = { state: data.state as "open" | "closed", headSha: data.head.sha };
    } catch (error) {
      if (!isNotFound(error)) throw error;
      info = null;
    }
    prInfo.set(prNumber, info);
    if (info?.state === "open") {
      const { data } = await octokit.rest.repos.listCommits({
        owner: inputs.owner,
        repo: inputs.repo,
        sha: info.headSha,
        per_page: inputs.keepRecentCommits,
      });
      keepShasByPr.set(prNumber, new Set(data.map((c) => c.sha.slice(0, 8))));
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
        : `PR #${item.prNumber} open, commit ${item.shortSha} older than HEAD~${inputs.keepRecentCommits - 1} of head`;
    core.info(
      `  ${inputs.dryRun ? "would delete" : "delete"}: ${item.packageName}@${item.versionName} (${reasonText})`,
    );
  }
  for (const item of skipped) {
    core.info(`  skip (PR #${item.prNumber} not found): ${item.packageName}@${item.versionName}`);
  }

  if (!inputs.dryRun) {
    const limit = pLimit(inputs.concurrency);
    await Promise.all(
      pending.map((item) =>
        limit(async () => {
          try {
            await octokit.rest.packages.deletePackageVersionForOrg({
              org: inputs.owner,
              package_type: "npm",
              package_name: item.packageName,
              package_version_id: item.versionId,
            });
          } catch (error) {
            // 404 means it's already gone — idempotent retry.
            if (!isNotFound(error)) throw error;
          }
        }),
      ),
    );
  }

  const closed = pending.filter((p) => p.reason === "pr-closed").length;
  const stale = pending.filter((p) => p.reason === "stale-commit").length;
  core.info(
    `Done: ${inputs.dryRun ? "would have deleted" : "deleted"} ${pending.length} ` +
      `(${closed} closed-PR, ${stale} stale-commit), ` +
      `kept ${keptForOpenPr} (open PR, within last ${inputs.keepRecentCommits} commits of head), ` +
      `skipped ${skipped.length} (PR not found).`,
  );
}

run().catch((error: unknown) => {
  core.setFailed(error instanceof Error ? error.message : String(error));
});
