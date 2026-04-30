#!/usr/bin/env bun
/**
 * branch-summary.ts — assemble a markdown PR-body draft from current branch state.
 *
 * Stitches together:
 *   - branch name and base ref
 *   - shortstat diff vs base
 *   - commit list (oldest → newest)
 *   - categorized affected summary (via scripts/affected.ts logic, not subprocess)
 *
 * Designed for the workflow "I want to open a PR and need a body draft".
 * Output is markdown to stdout; pipe into `gh pr create --body-file -` or
 * a tmpfile, then edit.
 *
 * Usage:
 *   bun scripts/branch-summary.ts                  # vs main
 *   bun scripts/branch-summary.ts --base origin/main
 *   bun scripts/branch-summary.ts --no-affected    # skip soll affected (faster)
 *   bun scripts/branch-summary.ts --json           # machine-readable
 *
 * Failures degrade gracefully: missing base ref, no commits, soll
 * unavailable — each section reports its own absence rather than aborting.
 */

import { spawnSync } from "node:child_process";

// ── Args ──────────────────────────────────────────────────────────────

interface Args {
  base: string;
  affected: boolean;
  json: boolean;
  help: boolean;
}

function parseArgs(argv: string[]): Args {
  const args: Args = { base: "main", affected: true, json: false, help: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--help" || a === "-h") args.help = true;
    else if (a === "--json") args.json = true;
    else if (a === "--no-affected") args.affected = false;
    else if (a === "--base") args.base = argv[++i];
    else {
      console.error(`unknown arg: ${a}`);
      process.exit(2);
    }
  }
  return args;
}

function printHelp(): void {
  console.log(
    [
      "branch-summary.ts — markdown PR body draft from current branch state",
      "",
      "Usage:",
      "  bun scripts/branch-summary.ts [--base <ref>] [--no-affected] [--json]",
    ].join("\n"),
  );
}

// ── Git helpers ───────────────────────────────────────────────────────

/**
 * Run `git <args>` and return trimmed stdout, or `undefined` on error.
 * Silent on failure so callers can degrade gracefully.
 */
function git(args: string[]): string | undefined {
  const result = spawnSync("git", args, {
    stdio: ["ignore", "pipe", "ignore"],
    encoding: "utf8",
  });
  return result.status === 0 ? result.stdout.trim() : undefined;
}

interface GitState {
  branch: string;
  base: string;
  baseExists: boolean;
  shortstat: string;
  commits: string[];
}

function gatherGit(args: Args): GitState {
  const branch = git(["rev-parse", "--abbrev-ref", "HEAD"]) ?? "(detached)";
  const baseExists = git(["rev-parse", "--verify", "--quiet", args.base]) !== undefined;
  const shortstat = baseExists ? (git(["diff", "--shortstat", `${args.base}...HEAD`]) ?? "") : "";
  const commitsRaw = baseExists
    ? git(["log", "--oneline", "--reverse", `${args.base}..HEAD`])
    : undefined;
  const commits = commitsRaw ? commitsRaw.split("\n").filter(Boolean) : [];
  return { branch, base: args.base, baseExists, shortstat, commits };
}

// ── Affected (inline replica of categorization from affected.ts) ──────

interface AffectedFile {
  path: string;
}
interface AffectedData {
  files: AffectedFile[];
  changedFiles: AffectedFile[];
  changedPackages: string[];
}
interface AffectedEnvelope {
  ok: boolean;
  data: AffectedData;
}

const TEST_PATTERN = /(?:^|\/)(?:tests?|specs?|e2e|__tests__)(?:\/|$)|\.(?:test|spec)\.[^/]+$/i;
const CONFIG_EXTS = /\.(?:toml|json|yaml|yml|lock)$/i;
const CONFIG_NAMES =
  /^(?:Cargo\.toml|package\.json|tsconfig.*\.json|soll\.toml|bun\.lock|Cargo\.lock)$/;
const DOC_EXTS = /\.(?:md|mdx)$/i;

function categorize(path: string): "test" | "source" | "config" | "doc" | "other" {
  const basename = path.split("/").pop() ?? "";
  if (TEST_PATTERN.test(path)) return "test";
  if (DOC_EXTS.test(path)) return "doc";
  if (CONFIG_NAMES.test(basename) || CONFIG_EXTS.test(path)) return "config";
  if (/\.(?:rs|ts|tsx|mts|cts|js|jsx|mjs|cjs|kt|kts|php)$/i.test(path)) return "source";
  return "other";
}

interface AffectedSummary {
  changedCount: number;
  affectedCount: number;
  testCount: number;
  sourceCount: number;
  configCount: number;
  docCount: number;
  otherCount: number;
  packages: string[];
}

function gatherAffected(base: string): AffectedSummary | undefined {
  const result = spawnSync(
    "cargo",
    ["run", "--quiet", "--bin", "soll", "--", "affected", "--base", base],
    { stdio: ["ignore", "pipe", "ignore"], encoding: "utf8" },
  );
  if (result.status !== 0) return undefined;
  let env: AffectedEnvelope;
  try {
    env = JSON.parse(result.stdout) as AffectedEnvelope;
  } catch {
    return undefined;
  }
  const counts = { test: 0, source: 0, config: 0, doc: 0, other: 0 };
  for (const f of env.data.files) counts[categorize(f.path)]++;
  return {
    changedCount: env.data.changedFiles.length,
    affectedCount: env.data.files.length,
    testCount: counts.test,
    sourceCount: counts.source,
    configCount: counts.config,
    docCount: counts.doc,
    otherCount: counts.other,
    packages: [...env.data.changedPackages].sort(),
  };
}

// ── Render ────────────────────────────────────────────────────────────

function renderMarkdown(git: GitState, affected: AffectedSummary | undefined): string {
  const lines: string[] = [];
  lines.push(`## Summary`);
  lines.push("");
  lines.push(`Branch: \`${git.branch}\` → \`${git.base}\``);
  if (git.shortstat) lines.push(`Diff: ${git.shortstat.trim()}`);
  lines.push("");

  if (git.commits.length > 0) {
    lines.push(`## Commits (${git.commits.length})`);
    lines.push("");
    for (const c of git.commits) lines.push(`- ${c}`);
    lines.push("");
  } else if (!git.baseExists) {
    lines.push(`> base ref \`${git.base}\` not found; commits omitted`);
    lines.push("");
  } else {
    lines.push(`> no commits between \`${git.base}\` and HEAD`);
    lines.push("");
  }

  if (affected) {
    lines.push(`## Blast radius`);
    lines.push("");
    lines.push(`- ${affected.changedCount} files changed`);
    lines.push(`- ${affected.affectedCount} files affected (incl. transitive)`);
    const parts: string[] = [];
    if (affected.testCount > 0) parts.push(`tests: ${affected.testCount}`);
    if (affected.sourceCount > 0) parts.push(`sources: ${affected.sourceCount}`);
    if (affected.configCount > 0) parts.push(`configs: ${affected.configCount}`);
    if (affected.docCount > 0) parts.push(`docs: ${affected.docCount}`);
    if (affected.otherCount > 0) parts.push(`other: ${affected.otherCount}`);
    if (parts.length > 0) lines.push(`  - ${parts.join(", ")}`);
    if (affected.packages.length > 0) {
      lines.push(`- Packages: ${affected.packages.join(", ")}`);
    }
    lines.push("");
    lines.push(`## Verify`);
    lines.push("");
    lines.push("```bash");
    lines.push("cargo xtask verify --affected --json");
    lines.push("```");
    lines.push("");
  }

  lines.push(`---`);
  lines.push(``);
  lines.push(`_Draft generated by \`bun scripts/branch-summary.ts\`. Edit before submitting._`);
  return lines.join("\n");
}

// ── Main ──────────────────────────────────────────────────────────────

function main(): void {
  const args = parseArgs(process.argv.slice(2));
  if (args.help) {
    printHelp();
    return;
  }
  const gitState = gatherGit(args);
  const affected = args.affected && gitState.baseExists ? gatherAffected(args.base) : undefined;

  if (args.json) {
    console.log(JSON.stringify({ git: gitState, affected: affected ?? null }, null, 2));
    return;
  }
  console.log(renderMarkdown(gitState, affected));
}

main();
