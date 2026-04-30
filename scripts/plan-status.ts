#!/usr/bin/env bun
/**
 * plan-status.ts — show plan progress and the next unblocked task.
 *
 * Reads `docs/plans/todo/*.json` (and optionally `docs/plans/done/*.json`)
 * and reports per-plan progress plus the next actionable task across
 * all open plans. "Actionable" = status `pending` AND every entry in
 * `depends_on` already has status `done`.
 *
 * Designed for the moment "what should I work on next?" — saves
 * agents (and humans) from manually scanning JSON.
 *
 * Usage:
 *   bun scripts/plan-status.ts                       # all open plans
 *   bun scripts/plan-status.ts <plan-name>           # single plan
 *   bun scripts/plan-status.ts --next                # only print next task
 *   bun scripts/plan-status.ts --json                # machine-readable
 *
 * Plans without a recognized schema (older formats, missing `tasks`) are
 * skipped with a stderr note rather than failing the whole run.
 */

import { existsSync, readFileSync, readdirSync } from "node:fs";
import { basename, join } from "node:path";

// ── Schema ────────────────────────────────────────────────────────────

type TaskStatus = "pending" | "in-progress" | "done" | string;

interface Task {
  id: string;
  title: string;
  status: TaskStatus;
  depends_on?: string[];
  objective?: string;
  context_files?: string[];
}

interface Plan {
  name?: string;
  brief?: string;
  tasks?: Task[];
}

interface ParsedPlan {
  file: string;
  name: string;
  tasks: Task[];
}

interface PlanProgress {
  plan: ParsedPlan;
  done: number;
  inProgress: number;
  pending: number;
  blocked: number; // pending tasks with unmet dependencies
  total: number;
  nextActionable: Task | undefined;
}

// ── Args ──────────────────────────────────────────────────────────────

interface Args {
  plan?: string;
  next: boolean;
  json: boolean;
  help: boolean;
}

function parseArgs(argv: string[]): Args {
  const args: Args = { next: false, json: false, help: false };
  for (const a of argv) {
    if (a === "--help" || a === "-h") args.help = true;
    else if (a === "--json") args.json = true;
    else if (a === "--next") args.next = true;
    else if (a.startsWith("--")) {
      console.error(`unknown arg: ${a}`);
      process.exit(2);
    } else {
      args.plan = a;
    }
  }
  return args;
}

function printHelp(): void {
  console.log(
    [
      "plan-status.ts — show plan progress and next unblocked task",
      "",
      "Usage:",
      "  bun scripts/plan-status.ts [<plan-name>] [--next] [--json]",
      "",
      "Without args, prints summary across all plans in docs/plans/todo/.",
    ].join("\n"),
  );
}

// ── Plan loading ──────────────────────────────────────────────────────

const TODO_DIR = "docs/plans/todo";

function loadPlans(filter?: string): ParsedPlan[] {
  if (!existsSync(TODO_DIR)) {
    console.error(`no plans dir at ${TODO_DIR}`);
    return [];
  }
  const out: ParsedPlan[] = [];
  for (const f of readdirSync(TODO_DIR).sort()) {
    if (!f.endsWith(".json")) continue;
    const file = join(TODO_DIR, f);
    let raw: string;
    try {
      raw = readFileSync(file, "utf8");
    } catch (e) {
      console.error(`skip ${f}: ${(e as Error).message}`);
      continue;
    }
    let plan: Plan;
    try {
      plan = JSON.parse(raw) as Plan;
    } catch (e) {
      console.error(`skip ${f}: invalid JSON (${(e as Error).message})`);
      continue;
    }
    const tasks = plan.tasks;
    if (!Array.isArray(tasks)) {
      // After the schema migration (PR #109) every plan has tasks:[]
      // even when empty. A missing tasks[] now means a genuinely
      // malformed file — fail loud rather than silently skip so the
      // contributor catches it before merging.
      console.error(`malformed plan ${f}: no tasks[] array`);
      console.error(`run \`bun scripts/check-plans.ts\` for details`);
      continue;
    }
    const name = plan.name ?? basename(f, ".json");
    if (filter && name !== filter && basename(f, ".json") !== filter) continue;
    out.push({ file, name, tasks });
  }
  return out;
}

// ── Progress computation ──────────────────────────────────────────────

/**
 * Find the first pending task whose every dependency is done. Tasks are
 * scanned in array order, so plan authors control priority by ordering.
 * Returns undefined if all tasks are done or all pending tasks are
 * blocked by unmet dependencies.
 */
function nextActionable(tasks: Task[]): Task | undefined {
  const doneIds = new Set(tasks.filter((t) => t.status === "done").map((t) => t.id));
  for (const t of tasks) {
    if (t.status !== "pending") continue;
    const deps = t.depends_on ?? [];
    if (deps.every((d) => doneIds.has(d))) return t;
  }
  return undefined;
}

function computeProgress(plan: ParsedPlan): PlanProgress {
  const tasks = plan.tasks;
  let done = 0;
  let inProgress = 0;
  let pending = 0;
  let blocked = 0;
  const doneIds = new Set(tasks.filter((t) => t.status === "done").map((t) => t.id));
  for (const t of tasks) {
    if (t.status === "done") done++;
    else if (t.status === "in-progress") inProgress++;
    else if (t.status === "pending") {
      pending++;
      const deps = t.depends_on ?? [];
      if (!deps.every((d) => doneIds.has(d))) blocked++;
    }
  }
  return {
    plan,
    done,
    inProgress,
    pending,
    blocked,
    total: tasks.length,
    nextActionable: nextActionable(tasks),
  };
}

// ── Output ────────────────────────────────────────────────────────────

function progressBar(done: number, total: number): string {
  if (total === 0) return "[]";
  const width = 20;
  const filled = Math.round((done / total) * width);
  return `[${"█".repeat(filled)}${"·".repeat(width - filled)}]`;
}

function printPlan(p: PlanProgress, showTask: boolean): void {
  const pct = p.total > 0 ? Math.round((p.done / p.total) * 100) : 0;
  console.log(`${p.plan.name}  ${progressBar(p.done, p.total)} ${p.done}/${p.total} (${pct}%)`);
  const parts: string[] = [];
  if (p.inProgress > 0) parts.push(`${p.inProgress} in progress`);
  if (p.pending > 0) parts.push(`${p.pending} pending`);
  if (p.blocked > 0) parts.push(`${p.blocked} blocked`);
  if (parts.length > 0) console.log(`  ${parts.join(", ")}`);
  if (showTask && p.nextActionable) {
    const t = p.nextActionable;
    console.log(`  next: ${t.id}  ${t.title}`);
    if (t.objective) {
      const obj = t.objective.split("\n")[0].slice(0, 120);
      console.log(`        ${obj}${obj.length === 120 ? "…" : ""}`);
    }
  } else if (showTask && p.pending > 0 && p.blocked === p.pending) {
    console.log(`  (all pending tasks blocked by dependencies)`);
  }
  console.log("");
}

function main(): void {
  const args = parseArgs(process.argv.slice(2));
  if (args.help) {
    printHelp();
    return;
  }
  const plans = loadPlans(args.plan);
  if (plans.length === 0) {
    if (args.plan) {
      console.error(`no plan found matching "${args.plan}"`);
      process.exit(1);
    }
    console.log("no plans with recognized schema in docs/plans/todo/");
    return;
  }
  const progress = plans.map(computeProgress);

  if (args.json) {
    console.log(
      JSON.stringify(
        progress.map((p) => ({
          name: p.plan.name,
          file: p.plan.file,
          total: p.total,
          done: p.done,
          inProgress: p.inProgress,
          pending: p.pending,
          blocked: p.blocked,
          nextActionable: p.nextActionable
            ? {
                id: p.nextActionable.id,
                title: p.nextActionable.title,
                status: p.nextActionable.status,
              }
            : null,
        })),
        null,
        2,
      ),
    );
    return;
  }

  if (args.next) {
    // Find globally next-actionable across all plans (first one in plan order).
    for (const p of progress) {
      if (p.nextActionable) {
        const t = p.nextActionable;
        console.log(`${p.plan.name}: ${t.id}  ${t.title}`);
        if (t.objective) console.log("");
        if (t.objective) console.log(t.objective);
        return;
      }
    }
    console.log("no actionable task across open plans");
    return;
  }

  for (const p of progress) printPlan(p, true);
}

main();
