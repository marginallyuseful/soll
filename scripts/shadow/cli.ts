/**
 * Shadow CLI subcommand functions (testable, pure-ish).
 *
 * These are the business logic for the CLI, separated from argument parsing
 * so they can be unit tested independently. Each function is side-effect-ful
 * (reads/writes files) but parameterized so tests can inject paths and deps.
 */

import { readFileSync, writeFileSync, existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import type { ChangeRecord, MissTag } from "./types.ts";
import type { RepoConfig } from "./repos.ts";
import { REPOS } from "./repos.ts";
import { replayChange, type ReplayDeps } from "./replay.ts";
import { aggregate, validateReport, type Report, type RepoMeta } from "./aggregate.ts";

/**
 * Run the replay driver on one repo, processing all changes from changesPath.
 *
 * changesPath JSON schema: Array<{ changeId: string; base: string; head: string; source: "replay" | "red-ci" }>
 *
 * Writes ChangeRecord[] to `<outDir>/<repoName>.json` (pretty JSON).
 *
 * @param repoName - Name key from REPOS
 * @param repoRoot - Filesystem path to the cloned repo
 * @param changesPath - Path to changes.json (array of change descriptors)
 * @param outDir - Directory to write results file
 * @param deps - Injectable dependencies for testing
 */
export async function runRepo(
  repoName: string,
  repoRoot: string,
  changesPath: string,
  outDir: string,
  deps?: ReplayDeps,
  quarantine?: string[],
): Promise<void> {
  const repo = REPOS.find((r) => r.name === repoName);
  if (!repo) {
    throw new Error(`Unknown repo: ${repoName}. Available: ${REPOS.map((r) => r.name).join(", ")}`);
  }

  const changesJson = readFileSync(changesPath, "utf8");
  const changes = JSON.parse(changesJson) as Array<{
    changeId: string;
    base: string;
    head: string;
    source: "replay" | "red-ci";
  }>;

  const records: ChangeRecord[] = [];
  for (const change of changes) {
    const mergedDeps: ReplayDeps | undefined =
      deps || quarantine ? { ...deps, quarantine: quarantine ?? deps?.quarantine } : undefined;
    const record = await replayChange(repo, repoRoot, change.base, change.head, mergedDeps);
    record.changeId = change.changeId;
    record.source = change.source;
    records.push(record);
  }

  // Ensure the output directory exists before writing. Without this, a missing
  // --out dir crashes writeFileSync with ENOENT only AFTER every (expensive)
  // replay has run — losing all results.
  mkdirSync(outDir, { recursive: true });
  const outPath = join(outDir, `${repoName}.json`);
  writeFileSync(outPath, JSON.stringify(records, null, 2) + "\n");
}

/**
 * Validate that every REPOS entry has a valid results file in outDir.
 *
 * Returns an array of problems (empty = success). Each problem is a
 * human-readable string describing what's missing or invalid.
 *
 * @param outDir - Directory containing repo results files
 * @returns Array of problem strings (empty if all good)
 */
export function checkResults(outDir: string): string[] {
  const problems: string[] = [];

  for (const repo of REPOS) {
    const resultPath = join(outDir, `${repo.name}.json`);
    if (!existsSync(resultPath)) {
      problems.push(`Missing results file for repo: ${repo.name} (expected ${resultPath})`);
      continue;
    }

    try {
      const content = readFileSync(resultPath, "utf8");
      const records = JSON.parse(content);

      if (!Array.isArray(records)) {
        problems.push(`Invalid results file for ${repo.name}: not an array`);
        continue;
      }

      for (const [i, record] of records.entries()) {
        if (typeof record !== "object" || record === null) {
          problems.push(`Invalid record ${i} in ${repo.name}: not an object`);
          continue;
        }

        const required = [
          "repo",
          "changeId",
          "source",
          "selected",
          "flips",
          "totalTests",
          "sound",
          "misses",
          "prunedFraction",
        ];
        for (const field of required) {
          if (!(field in record)) {
            problems.push(`Invalid record ${i} in ${repo.name}: missing field ${field}`);
          }
        }
      }
    } catch (e) {
      problems.push(`Failed to parse results file for ${repo.name}: ${(e as Error).message}`);
    }
  }

  return problems;
}

/**
 * Generate the final report from all repo results.
 *
 * Reads all `<outDir>/<name>.json` files, aggregates them into a Report,
 * and writes:
 * - reportJsonPath: the full Report JSON
 * - reportMdPath: a human-readable Markdown summary
 *
 * tagsPath (optional): JSON file mapping `${repo}:${changeId}` to MissTag.
 *
 * @param outDir - Directory containing repo results
 * @param tagsPath - Optional path to miss-tags.json
 * @param reportJsonPath - Path to write report.json
 * @param reportMdPath - Path to write the Markdown summary
 */
export function generateReport(
  outDir: string,
  tagsPath: string | undefined,
  reportJsonPath: string,
  reportMdPath: string,
): void {
  let tags: Record<string, MissTag> = {};
  if (tagsPath && existsSync(tagsPath)) {
    const tagsJson = readFileSync(tagsPath, "utf8");
    tags = JSON.parse(tagsJson) as Record<string, MissTag>;
  }

  const allRecords: ChangeRecord[] = [];
  for (const repo of REPOS) {
    const resultPath = join(outDir, `${repo.name}.json`);
    if (existsSync(resultPath)) {
      const content = readFileSync(resultPath, "utf8");
      const records = JSON.parse(content) as ChangeRecord[];
      allRecords.push(...records);
    }
  }

  const repos: RepoMeta[] = REPOS.map((r) => ({ repo: r.name, messy: r.messy }));
  const report = aggregate(allRecords, repos, tags);

  writeFileSync(reportJsonPath, JSON.stringify(report, null, 2) + "\n");

  const markdown = generateMarkdown(report, repos);
  writeFileSync(reportMdPath, markdown);
}

/**
 * Generate a Markdown summary from the Report.
 *
 * Includes:
 * - Corpus list
 * - Total misses with per-miss repo:changeId + tag
 * - Median pruning on messy repos
 * - Per-repo pruning distribution table
 */
function generateMarkdown(report: Report, repos: RepoMeta[]): string {
  const lines: string[] = [];

  lines.push("# Soundness Shadow Validation Report");
  lines.push("");
  lines.push("## Corpus");
  lines.push("");
  for (const r of repos) {
    lines.push(`- **${r.repo}** (${r.messy ? "messy" : "clean"})`);
  }
  lines.push("");

  lines.push("## Headline Numbers");
  lines.push("");
  lines.push(`### (a) Total Misses: ${report.totalMisses}`);
  lines.push("");
  if (report.misses.length > 0) {
    lines.push("**Miss Details:**");
    lines.push("");
    for (const miss of report.misses) {
      const tag = miss.tag === "untagged" ? "⚠️ UNTAGGED" : miss.tag;
      lines.push(`- ${miss.repo}:${miss.changeId} — **${tag}** (${miss.testIds.length} test(s))`);
    }
    lines.push("");
  } else {
    lines.push("No misses recorded.");
    lines.push("");
  }

  lines.push(
    `### (b) Median Pruning (Messy Repos): ${(report.medianPruningMessy * 100).toFixed(1)}%`,
  );
  lines.push("");

  lines.push("## Per-Repo Pruning Distribution");
  lines.push("");
  lines.push("| Repo | Messy | Median Pruning | Sample Size |");
  lines.push("|------|-------|----------------|-------------|");
  for (const rp of report.perRepoPruning) {
    const pct = (rp.median * 100).toFixed(1);
    const messy = rp.messy ? "yes" : "no";
    lines.push(`| ${rp.repo} | ${messy} | ${pct}% | ${rp.n} |`);
  }
  lines.push("");

  return lines.join("\n");
}

/**
 * Validate the report and return problems (empty = success).
 *
 * Runs validateReport() on the Report loaded from reportJsonPath.
 *
 * @param reportJsonPath - Path to the report.json file
 * @returns Array of problem strings (empty if valid)
 */
export function checkReport(reportJsonPath: string): string[] {
  if (!existsSync(reportJsonPath)) {
    return [`Report file not found: ${reportJsonPath}`];
  }

  const content = readFileSync(reportJsonPath, "utf8");
  const report = JSON.parse(content) as Report;

  return validateReport(report);
}
