#!/usr/bin/env bun
/**
 * telemetry-summary.ts — aggregate .pi/telemetry/*.jsonl into useful stats.
 *
 * Companion to .pi/extensions/telemetry.ts which writes the JSONL records.
 * Aggregates per-tool counts, duration percentiles, error rates, and block
 * counts so you can see which tools the agent actually uses, which fail
 * most, and whether your hooks fire as designed.
 *
 * Usage:
 *   bun scripts/telemetry-summary.ts                    # last 7 days, all sessions
 *   bun scripts/telemetry-summary.ts --days 30          # last 30 days
 *   bun scripts/telemetry-summary.ts --session <id>     # single session
 *   bun scripts/telemetry-summary.ts --tool soll_verify # one tool
 *   bun scripts/telemetry-summary.ts --json             # machine-readable
 *
 * No I/O over the network; everything is local-only.
 */

import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

// ── Schema (must match telemetry.ts) ──────────────────────────────────

interface Record {
  ts: string;
  sessionId: string;
  toolName: string;
  durationMs: number | null;
  ok: boolean;
  isError: boolean;
  blocked: string | null;
}

// ── Args ──────────────────────────────────────────────────────────────

interface Args {
  days: number;
  session?: string;
  tool?: string;
  json: boolean;
  help: boolean;
}

function parseArgs(argv: string[]): Args {
  const args: Args = { days: 7, json: false, help: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--help" || a === "-h") args.help = true;
    else if (a === "--json") args.json = true;
    else if (a === "--days") args.days = Number.parseInt(argv[++i] ?? "7", 10);
    else if (a === "--session") args.session = argv[++i];
    else if (a === "--tool") args.tool = argv[++i];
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
      "telemetry-summary.ts — aggregate .pi/telemetry/*.jsonl",
      "",
      "Usage:",
      "  bun scripts/telemetry-summary.ts [--days N] [--session <id>] [--tool <name>] [--json]",
      "",
      "Without args, summarizes the last 7 days across all sessions.",
    ].join("\n"),
  );
}

// ── Loaders ───────────────────────────────────────────────────────────

const TELEMETRY_DIR = ".pi/telemetry";

/** List daily logs newer than `cutoff` (epoch ms). */
function listLogs(cutoff: number): string[] {
  if (!existsSync(TELEMETRY_DIR)) return [];
  return readdirSync(TELEMETRY_DIR)
    .filter((f) => f.endsWith(".jsonl"))
    .map((f) => join(TELEMETRY_DIR, f))
    .filter((p) => {
      try {
        return statSync(p).mtimeMs >= cutoff;
      } catch {
        return false;
      }
    })
    .sort();
}

function loadRecords(args: Args): Record[] {
  const cutoff = Date.now() - args.days * 24 * 60 * 60 * 1000;
  const out: Record[] = [];
  for (const file of listLogs(cutoff)) {
    let text: string;
    try {
      text = readFileSync(file, "utf8");
    } catch {
      continue;
    }
    for (const line of text.split("\n")) {
      if (!line.trim()) continue;
      try {
        const r = JSON.parse(line) as Record;
        if (args.session && r.sessionId !== args.session) continue;
        if (args.tool && r.toolName !== args.tool) continue;
        out.push(r);
      } catch {
        /* skip malformed lines */
      }
    }
  }
  return out;
}

// ── Aggregation ───────────────────────────────────────────────────────

interface ToolStats {
  tool: string;
  count: number;
  errors: number;
  blocks: number;
  errorRate: number;
  blockRate: number;
  p50ms: number | null;
  p95ms: number | null;
}

function quantile(sorted: number[], q: number): number | null {
  if (sorted.length === 0) return null;
  const idx = Math.min(sorted.length - 1, Math.floor(sorted.length * q));
  return sorted[idx];
}

function aggregate(records: Record[]): {
  total: number;
  sessions: number;
  perTool: ToolStats[];
} {
  const sessions = new Set(records.map((r) => r.sessionId));
  const byTool = new Map<string, Record[]>();
  for (const r of records) {
    let list = byTool.get(r.toolName);
    if (!list) {
      list = [];
      byTool.set(r.toolName, list);
    }
    list.push(r);
  }
  const perTool: ToolStats[] = [];
  for (const [tool, list] of byTool) {
    const errors = list.filter((r) => r.isError).length;
    const blocks = list.filter((r) => r.blocked !== null).length;
    const durations = list
      .map((r) => r.durationMs)
      .filter((d): d is number => typeof d === "number")
      .sort((a, b) => a - b);
    perTool.push({
      tool,
      count: list.length,
      errors,
      blocks,
      errorRate: list.length > 0 ? errors / list.length : 0,
      blockRate: list.length > 0 ? blocks / list.length : 0,
      p50ms: quantile(durations, 0.5),
      p95ms: quantile(durations, 0.95),
    });
  }
  perTool.sort((a, b) => b.count - a.count);
  return { total: records.length, sessions: sessions.size, perTool };
}

// ── Output ────────────────────────────────────────────────────────────

function fmt(n: number, precision = 0): string {
  return n.toLocaleString("en-US", { maximumFractionDigits: precision });
}

function reportText(args: Args, agg: ReturnType<typeof aggregate>): void {
  if (agg.total === 0) {
    console.log(`no telemetry records in the last ${args.days} day${args.days === 1 ? "" : "s"}`);
    if (args.session) console.log(`  filtered to session: ${args.session}`);
    if (args.tool) console.log(`  filtered to tool: ${args.tool}`);
    return;
  }
  console.log(
    `${fmt(agg.total)} tool call${agg.total === 1 ? "" : "s"} across ${fmt(agg.sessions)} session${agg.sessions === 1 ? "" : "s"} (last ${args.days}d)`,
  );
  console.log("");
  console.log("tool                              count   err%   block%    p50      p95");
  console.log("──────────────────────────────────────────────────────────────────────");
  for (const t of agg.perTool) {
    console.log(
      [
        t.tool.padEnd(33),
        fmt(t.count).padStart(6),
        `${fmt(t.errorRate * 100, 1)}%`.padStart(7),
        `${fmt(t.blockRate * 100, 1)}%`.padStart(8),
        (t.p50ms !== null ? `${fmt(t.p50ms)}ms` : "—").padStart(8),
        (t.p95ms !== null ? `${fmt(t.p95ms)}ms` : "—").padStart(8),
      ].join("  "),
    );
  }
}

// ── Main ──────────────────────────────────────────────────────────────

function main(): void {
  const args = parseArgs(process.argv.slice(2));
  if (args.help) {
    printHelp();
    return;
  }
  const records = loadRecords(args);
  const agg = aggregate(records);
  if (args.json) {
    console.log(JSON.stringify({ args, ...agg }, null, 2));
  } else {
    reportText(args, agg);
  }
}

main();
