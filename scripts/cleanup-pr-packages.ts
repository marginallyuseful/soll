#!/usr/bin/env bun
/**
 * Delete superseded GitHub Packages npm versions for the configured owner.
 *
 * Per-PR CI publishes ephemeral prerelease versions like
 * `0.0.0-pr.<number>.<sha>` to npm.pkg.github.com. They keep counting
 * toward the org's GitHub Packages storage quota indefinitely unless
 * pruned. This script deletes two classes of versions:
 *
 * 1. **Closed PRs** — every PR build is useless once the PR is merged
 *    or closed.
 * 2. **Stale commits on open PRs** — once a PR has been pushed past a
 *    given commit, older builds for that PR are superseded by newer
 *    ones; only the most recent `KEEP_RECENT_COMMITS` (default 2) on
 *    the PR's current head branch are retained.
 *
 * The version regex is intentionally narrow (`^0\.0\.0-pr\.\d+\.<hex>$`)
 * so stable releases are never touched.
 *
 * Usage:
 *   GH_TOKEN=... bun scripts/cleanup-pr-packages.ts [--dry-run]
 *
 * Env:
 *   GH_TOKEN              — token with `read:packages, delete:packages`
 *                           (or workflow `packages: write`) on the
 *                           owner, plus repo pull-request read access.
 *   OWNER                 — org or user that owns the packages (default
 *                           `marginallyuseful`).
 *   OWNER_TYPE            — `orgs` or `users` (default `orgs`).
 *   REPO                  — repository whose PRs to consult (default
 *                           `soll`).
 *   PACKAGE_PREFIX        — only packages whose name starts with this
 *                           prefix are considered (default `soll-`).
 *   KEEP_RECENT_COMMITS   — how many most-recent commits per open PR
 *                           keep their builds (default 3, i.e. HEAD,
 *                           HEAD~1, and HEAD~2).
 *
 * Flags:
 *   --dry-run             — log every deletion without performing it.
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
  head: { sha: string };
}

interface CommitSummary {
  sha: string;
}

/**
 * Run `gh api` and return parsed JSON stdout, retrying transient
 * failures with exponential backoff.
 *
 * Network blips, secondary rate limits, and the occasional GitHub
 * 5xx are transient and re-resolve quickly. 4xx (auth, not-found,
 * conflict) are caller errors and surface immediately.
 */
async function gh<T>(args: string[]): Promise<T> {
  const maxAttempts = 4;
  let lastError: GhError | undefined;
  for (let attempt = 1; attempt <= maxAttempts; attempt++) {
    const proc = spawn(["gh", "api", ...args], {
      stdout: "pipe",
      stderr: "pipe",
    });
    const [stdout, stderr, exitCode] = await Promise.all([
      new Response(proc.stdout).text(),
      new Response(proc.stderr).text(),
      proc.exited,
    ]);
    if (exitCode === 0) {
      // 204 No Content (e.g. DELETE) returns empty stdout; surface as null.
      return (stdout.trim() === "" ? null : JSON.parse(stdout)) as T;
    }
    lastError = new GhError(
      `gh api ${args.join(" ")} exited ${exitCode}: ${stderr.trim()}`,
      exitCode,
      stderr,
    );
    if (!isTransient(lastError) || attempt === maxAttempts) {
      throw lastError;
    }
    const delayMs = 500 * 2 ** (attempt - 1);
    console.error(`  retry ${attempt}/${maxAttempts - 1} in ${delayMs}ms: ${stderr.trim()}`);
    await new Promise((resolve) => setTimeout(resolve, delayMs));
  }
  throw lastError;
}

/** Heuristic: which `gh` failures are worth retrying. */
function isTransient(error: GhError): boolean {
  return (
    /context deadline exceeded/i.test(error.stderr) ||
    /HTTP 5\d\d/.test(error.stderr) ||
    /HTTP 429/.test(error.stderr) ||
    /timeout/i.test(error.stderr) ||
    /connection reset/i.test(error.stderr) ||
    /unexpected EOF/i.test(error.stderr) ||
    /TLS handshake/i.test(error.stderr) ||
    /no such host/i.test(error.stderr)
  );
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
 * Fetch the most recent `count` commit SHAs on a ref, newest first.
 *
 * Used to compute the "keep" set for an open PR: only versions whose
 * embedded short SHA matches one of these are still useful for testing.
 */
async function fetchRecentCommits(headSha: string, count: number): Promise<CommitSummary[]> {
  try {
    return await gh<CommitSummary[]>([
      `/repos/${owner}/${repo}/commits?sha=${headSha}&per_page=${count}`,
    ]);
  } catch (error) {
    if (isNotFound(error)) return [];
    throw error;
  }
}

/**
 * Pull request prerelease tag, e.g. `0.0.0-pr.91.abc12345`.
 *
 * The CI publish step in `.github/workflows/ci.yml` builds versions with
 * exactly this shape; anything else is a permanent release we must not
 * touch. The trailing capture is the 8-char short SHA the publish step
 * derives from the commit hash.
 */
const PR_VERSION = /^0\.0\.0-pr\.(\d+)\.([0-9a-f]+)$/;

interface ParsedVersion {
  prNumber: number;
  shortSha: string;
}

/** Extract the PR number and short SHA, or null if it's not a PR build. */
function parsePrVersion(versionName: string): ParsedVersion | null {
  const match = PR_VERSION.exec(versionName);
  if (!match) return null;
  return { prNumber: Number(match[1]), shortSha: match[2]! };
}

type DeleteReason = "pr-closed" | "stale-commit";

interface PendingDeletion {
  packageName: string;
  versionId: number;
  versionName: string;
  prNumber: number;
  shortSha: string;
  reason: DeleteReason;
}

/**
 * Number of most-recent commits per open PR whose builds we keep.
 *
 * Default 3 — anything strictly older than HEAD~2 on an open PR's head
 * branch is superseded by a newer push, or simply uninteresting once
 * the latest CI runs are green. Pruning them keeps quota usage
 * proportional to active testing rather than total push history.
 */
const KEEP_RECENT_COMMITS = Number(process.env.KEEP_RECENT_COMMITS ?? "3");

interface VersionParse {
  packageName: string;
  versionId: number;
  versionName: string;
  prNumber: number;
  shortSha: string;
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

  const parsed: VersionParse[] = [];

  for (const pkg of packages) {
    const versions = await listPackageVersions(pkg.name);
    for (const version of versions) {
      const info = parsePrVersion(version.name);
      if (info === null) continue;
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
    console.error("No PR-prerelease versions found.");
    return;
  }

  const uniquePrs = [...new Set(parsed.map((p) => p.prNumber))].sort((a, b) => a - b);
  console.error(
    `Found ${parsed.length} PR-prerelease version(s) across ${uniquePrs.length} PR(s).`,
  );

  const prStates = new Map<number, PullRequest | null>();
  const keepShasByPr = new Map<number, Set<string>>();
  for (const prNumber of uniquePrs) {
    const pr = await fetchPullRequest(prNumber);
    prStates.set(prNumber, pr);
    if (pr === null || pr.state !== "open") continue;
    const recent = await fetchRecentCommits(pr.head.sha, KEEP_RECENT_COMMITS);
    keepShasByPr.set(prNumber, new Set(recent.map((c) => c.sha.slice(0, 8))));
  }

  const pending: PendingDeletion[] = [];
  const skipped: VersionParse[] = [];
  let keptForOpenPr = 0;

  for (const item of parsed) {
    const pr = prStates.get(item.prNumber);
    if (pr === null || pr === undefined) {
      skipped.push(item);
      continue;
    }
    if (pr.state === "closed") {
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

  let deleted = 0;
  for (const item of pending) {
    const action = dryRun ? "would delete" : "delete";
    const reasonText =
      item.reason === "pr-closed"
        ? `PR #${item.prNumber} closed`
        : `PR #${item.prNumber} open, commit ${item.shortSha} older than HEAD~${KEEP_RECENT_COMMITS - 1} of head`;
    console.error(`  ${action}: ${item.packageName}@${item.versionName} (${reasonText})`);
    if (!dryRun) {
      await deletePackageVersion(item.packageName, item.versionId);
    }
    deleted++;
  }
  for (const item of skipped) {
    console.error(
      `  skip (PR #${item.prNumber} not found): ${item.packageName}@${item.versionName}`,
    );
  }

  const closed = pending.filter((p) => p.reason === "pr-closed").length;
  const stale = pending.filter((p) => p.reason === "stale-commit").length;
  console.error(
    `Done: ${dryRun ? "would have deleted" : "deleted"} ${deleted} ` +
      `(${closed} closed-PR, ${stale} stale-commit), ` +
      `kept ${keptForOpenPr} (open PR, within last ${KEEP_RECENT_COMMITS} commits of head), ` +
      `skipped ${skipped.length} (PR not found).`,
  );
}

await main();
