#!/usr/bin/env bun
/**
 * affected.ts — print a categorized summary of what would be affected
 * by the current branch's changes (or an explicit changed-file list).
 *
 * Wraps `soll affected` so agents and humans can see the blast radius
 * at a glance without parsing the raw JSON envelope. Categorizes by
 * file kind (test / source / config / doc / other) and reports
 * suggested verify commands.
 *
 * Usage:
 *   bun scripts/affected.ts                          # vs main (default base)
 *   bun scripts/affected.ts --base origin/main       # explicit base ref
 *   bun scripts/affected.ts --changed a.rs b.ts      # explicit file list
 *   bun scripts/affected.ts --json                   # machine-readable
 *
 * Output sections (text mode):
 *   Changed:        N files git knows changed
 *   Affected:       M files reachable via import graph (incl. tests)
 *     tests:        T  (matches /test|spec|e2e/)
 *     sources:      S
 *     configs:      C  (Cargo.toml, package.json, *.json, *.toml)
 *     docs:         D  (*.md, *.mdx)
 *     other:        O
 *   Packages:       K  (npm workspace packages affected)
 *   Verify:         cargo xtask verify --affected --json
 */

import { spawnSync } from "node:child_process";

interface AffectedFile {
  path: string;
  annotations?: Record<string, unknown>;
}

interface AffectedData {
  files: AffectedFile[];
  changedFiles: AffectedFile[];
  changedPackages: string[];
  nodeCount: number;
  edgeCount: number;
}

interface AffectedEnvelope {
  ok: boolean;
  data: AffectedData;
  errors?: unknown[];
}

// ── Args ──────────────────────────────────────────────────────────────

interface Args {
  base?: string;
  changed?: string[];
  json: boolean;
  help: boolean;
}

function parseArgs(argv: string[]): Args {
  const args: Args = { json: false, help: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--help" || a === "-h") args.help = true;
    else if (a === "--json") args.json = true;
    else if (a === "--base") args.base = argv[++i];
    else if (a === "--changed") {
      const list: string[] = [];
      while (i + 1 < argv.length && !argv[i + 1].startsWith("--")) {
        list.push(argv[++i]);
      }
      args.changed = list;
    } else {
      console.error(`unknown arg: ${a}`);
      process.exit(2);
    }
  }
  return args;
}

function printHelp(): void {
  console.log(
    [
      "affected.ts — categorized summary of soll affected output",
      "",
      "Usage:",
      "  bun scripts/affected.ts [--base <ref>] [--changed <files...>] [--json]",
      "",
      "Without --base or --changed, defaults to `--base main`.",
    ].join("\n"),
  );
}

// ── soll invocation ───────────────────────────────────────────────────

/**
 * Invoke `cargo run --quiet --bin soll -- affected ...` and parse JSON.
 * Errors out on non-zero exit or invalid JSON.
 */
function runSoll(args: Args): AffectedEnvelope {
  const sollArgs = ["run", "--quiet", "--bin", "soll", "--", "affected"];
  if (args.changed && args.changed.length > 0) {
    sollArgs.push("--changed", ...args.changed);
  } else {
    sollArgs.push("--base", args.base ?? "main");
  }
  const result = spawnSync("cargo", sollArgs, {
    stdio: ["ignore", "pipe", "inherit"],
    encoding: "utf8",
  });
  if (result.status !== 0) {
    console.error(`soll affected failed (exit ${result.status}). See stderr above.`);
    process.exit(result.status ?? 1);
  }
  try {
    return JSON.parse(result.stdout) as AffectedEnvelope;
  } catch (e) {
    console.error("failed to parse soll output as JSON:", (e as Error).message);
    process.exit(1);
  }
}

// ── Categorization ────────────────────────────────────────────────────

type Category = "test" | "source" | "config" | "doc" | "other";

const TEST_PATTERN = /(?:^|\/)(?:tests?|specs?|e2e|__tests__)(?:\/|$)|\.(?:test|spec)\.[^/]+$/i;
const CONFIG_EXTS = /\.(?:toml|json|yaml|yml|lock)$/i;
const CONFIG_NAMES =
  /^(?:Cargo\.toml|package\.json|tsconfig.*\.json|soll\.toml|bun\.lock|Cargo\.lock)$/;
const DOC_EXTS = /\.(?:md|mdx)$/i;

function categorize(path: string): Category {
  const basename = path.split("/").pop() ?? "";
  if (TEST_PATTERN.test(path)) return "test";
  if (DOC_EXTS.test(path)) return "doc";
  if (CONFIG_NAMES.test(basename) || CONFIG_EXTS.test(path)) return "config";
  if (/\.(?:rs|ts|tsx|mts|cts|js|jsx|mjs|cjs|kt|kts|php)$/i.test(path)) return "source";
  return "other";
}

interface Buckets {
  test: string[];
  source: string[];
  config: string[];
  doc: string[];
  other: string[];
}

function bucket(files: AffectedFile[]): Buckets {
  const out: Buckets = {
    test: [],
    source: [],
    config: [],
    doc: [],
    other: [],
  };
  for (const f of files) out[categorize(f.path)].push(f.path);
  for (const k of Object.keys(out) as (keyof Buckets)[]) out[k].sort();
  return out;
}

// ── Output ────────────────────────────────────────────────────────────

interface Summary {
  changedCount: number;
  affectedCount: number;
  packages: string[];
  buckets: Buckets;
  verifyCommand: string;
}

function buildSummary(env: AffectedEnvelope): Summary {
  const data = env.data;
  return {
    changedCount: data.changedFiles.length,
    affectedCount: data.files.length,
    packages: [...data.changedPackages].sort(),
    buckets: bucket(data.files),
    verifyCommand: "cargo xtask verify --affected --json",
  };
}

function printText(summary: Summary): void {
  const { changedCount, affectedCount, packages, buckets, verifyCommand } = summary;
  console.log(`Changed:   ${changedCount} file${changedCount === 1 ? "" : "s"}`);
  console.log(
    `Affected:  ${affectedCount} file${affectedCount === 1 ? "" : "s"} (incl. transitive)`,
  );
  console.log(`  tests:   ${buckets.test.length}`);
  console.log(`  sources: ${buckets.source.length}`);
  console.log(`  configs: ${buckets.config.length}`);
  console.log(`  docs:    ${buckets.doc.length}`);
  if (buckets.other.length > 0) console.log(`  other:   ${buckets.other.length}`);
  if (packages.length > 0) {
    console.log(`Packages:  ${packages.length} (${packages.join(", ")})`);
  }
  console.log(`Verify:    ${verifyCommand}`);
}

function main(): void {
  const args = parseArgs(process.argv.slice(2));
  if (args.help) {
    printHelp();
    return;
  }
  const env = runSoll(args);
  const summary = buildSummary(env);
  if (args.json) {
    console.log(JSON.stringify(summary, null, 2));
  } else {
    printText(summary);
  }
}

main();
