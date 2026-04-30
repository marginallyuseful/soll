#!/usr/bin/env bun
/**
 * Delete GitHub Packages npm versions whose owning pull request is closed.
 *
 * Per-PR CI publishes ephemeral prerelease versions like
 * `0.0.0-pr.<number>.<sha>` to npm.pkg.github.com. They never become
 * useful again once the PR is closed (merged or not), but they keep
 * counting toward the org's GitHub Packages storage quota until deleted.
 *
 * This script enumerates the org's npm packages, parses each version's
 * embedded PR number, asks the GitHub API whether that PR is closed,
 * and deletes versions for closed PRs.
 *
 * Usage:
 *   GH_TOKEN=... bun scripts/cleanup-pr-packages.ts [--dry-run]
 *
 * Env:
 *   GH_TOKEN       — token with `read:packages, delete:packages` (or
 *                    workflow `packages: write`) on the owner, plus repo
 *                    pull-request read access.
 *   OWNER          — GitHub org or user that owns the packages (default
 *                    `marginallyuseful`).
 *   OWNER_TYPE     — `orgs` or `users` (default `orgs`).
 *   REPO           — repository whose PRs to consult (default `soll`).
 *   PACKAGE_PREFIX — only packages whose name starts with this prefix
 *                    are considered (default `soll-`).
 *
 * Flags:
 *   --dry-run      — log every deletion without performing it.
 */

import { parseArgs } from "util";
import { spawn } from "bun";

const { values } = parseArgs({
  args: process.argv.slice(2),
  options: {
    "dry-run": { type: "boolean", default: false },
  },
  allowPositionals: false,
  strict: true,
});

const dryRun = values["dry-run"] ?? false;
const owner = process.env.OWNER ?? "marginallyuseful";
const ownerType = (process.env.OWNER_TYPE ?? "orgs") as "orgs" | "users";
const repo = process.env.REPO ?? "soll";
const packagePrefix = process.env.PACKAGE_PREFIX ?? "soll-";

if (!process.env.GH_TOKEN && !process.env.GITHUB_TOKEN) {
  console.error("error: GH_TOKEN (or GITHUB_TOKEN) must be set");
  process.exit(1);
}

interface PackageSummary {
  name: string;
  package_type: string;
}

interface PackageVersion {
  id: number;
  name: string;
}

interface PullRequest {
  number: number;
  state: "open" | "closed";
  merged_at: string | null;
}

/** Run `gh api` and return parsed JSON stdout. */
async function gh<T>(args: string[]): Promise<T> {
  const proc = spawn(["gh", "api", ...args], {
    stdout: "pipe",
    stderr: "pipe",
  });
  const [stdout, stderr, exitCode] = await Promise.all([
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
    proc.exited,
  ]);
  if (exitCode !== 0) {
    throw new GhError(
      `gh api ${args.join(" ")} exited ${exitCode}: ${stderr.trim()}`,
      exitCode,
      stderr,
    );
  }
  return JSON.parse(stdout) as T;
}

/** Distinguishes failures from `gh` so callers can match on exit code or stderr. */
class GhError extends Error {
  exitCode: number;
  stderr: string;
  constructor(message: string, exitCode: number, stderr: string) {
    super(message);
    this.exitCode = exitCode;
    this.stderr = stderr;
  }
}

/** A 404 from the GitHub API surfaces as a non-zero `gh` exit with this body marker. */
function isNotFound(error: unknown): boolean {
  return error instanceof GhError && /HTTP 404/.test(error.stderr);
}

/** List every npm package owned by the configured owner, following pagination. */
async function listNpmPackages(): Promise<PackageSummary[]> {
  const path = `/${ownerType}/${owner}/packages?package_type=npm&per_page=100`;
  return await gh<PackageSummary[]>(["--paginate", path]);
}

/** List every version of a single npm package, following pagination. */
async function listPackageVersions(packageName: string): Promise<PackageVersion[]> {
  const encoded = encodeURIComponent(packageName);
  const path = `/${ownerType}/${owner}/packages/npm/${encoded}/versions?per_page=100`;
  return await gh<PackageVersion[]>(["--paginate", path]);
}

/** Delete one version. Swallows 404 (already gone) so retries are safe. */
async function deletePackageVersion(packageName: string, versionId: number): Promise<void> {
  const encoded = encodeURIComponent(packageName);
  const path = `/${ownerType}/${owner}/packages/npm/${encoded}/versions/${versionId}`;
  try {
    await gh(["-X", "DELETE", path]);
  } catch (error) {
    if (isNotFound(error)) return;
    throw error;
  }
}

/** Look up a single PR — returns null if the PR doesn't exist (e.g. wrong repo). */
async function fetchPullRequest(prNumber: number): Promise<PullRequest | null> {
  try {
    return await gh<PullRequest>([`/repos/${owner}/${repo}/pulls/${prNumber}`]);
  } catch (error) {
    if (isNotFound(error)) return null;
    throw error;
  }
}

/**
 * Pull request prerelease tag, e.g. `0.0.0-pr.91.abc12345`.
 *
 * The CI publish step in `.github/workflows/ci.yml` builds versions with
 * exactly this shape; anything else is a permanent release we must not
 * touch.
 */
const PR_VERSION = /^0\.0\.0-pr\.(\d+)\./;

/** Extract the PR number from a version string, or null if it's not a PR build. */
function parsePrNumber(versionName: string): number | null {
  const match = PR_VERSION.exec(versionName);
  return match ? Number(match[1]) : null;
}

interface PendingDeletion {
  packageName: string;
  versionId: number;
  versionName: string;
  prNumber: number;
}

async function main(): Promise<void> {
  console.error(`Listing npm packages owned by ${ownerType}/${owner}…`);
  const packages = (await listNpmPackages()).filter((p) => p.name.startsWith(packagePrefix));

  if (packages.length === 0) {
    console.error(`No packages matching prefix "${packagePrefix}" found.`);
    return;
  }
  console.error(
    `Found ${packages.length} matching package(s): ${packages.map((p) => p.name).join(", ")}`,
  );

  const pending: PendingDeletion[] = [];

  for (const pkg of packages) {
    const versions = await listPackageVersions(pkg.name);
    for (const version of versions) {
      const prNumber = parsePrNumber(version.name);
      if (prNumber === null) continue;
      pending.push({
        packageName: pkg.name,
        versionId: version.id,
        versionName: version.name,
        prNumber,
      });
    }
  }

  if (pending.length === 0) {
    console.error("No PR-prerelease versions found.");
    return;
  }

  const uniquePrs = [...new Set(pending.map((p) => p.prNumber))].sort((a, b) => a - b);
  console.error(
    `Found ${pending.length} PR-prerelease version(s) across ${uniquePrs.length} PR(s).`,
  );

  const prStates = new Map<number, PullRequest | null>();
  for (const prNumber of uniquePrs) {
    prStates.set(prNumber, await fetchPullRequest(prNumber));
  }

  let deleted = 0;
  let kept = 0;
  let missing = 0;

  for (const item of pending) {
    const pr = prStates.get(item.prNumber);
    if (pr === null || pr === undefined) {
      console.error(
        `  skip (PR #${item.prNumber} not found): ${item.packageName}@${item.versionName}`,
      );
      missing++;
      continue;
    }
    if (pr.state !== "closed") {
      kept++;
      continue;
    }
    const action = dryRun ? "would delete" : "delete";
    console.error(
      `  ${action}: ${item.packageName}@${item.versionName} (PR #${item.prNumber} closed)`,
    );
    if (!dryRun) {
      await deletePackageVersion(item.packageName, item.versionId);
    }
    deleted++;
  }

  console.error(
    `Done: ${dryRun ? "would have deleted" : "deleted"} ${deleted}, kept ${kept} (open PR), skipped ${missing} (PR not found).`,
  );
}

await main();
