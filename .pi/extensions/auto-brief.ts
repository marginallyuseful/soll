/**
 * Auto-brief extension — gives every pi session a one-line situation report
 * in the footer and a richer, system-prompt-injected brief on the first turn.
 *
 * Solves the "where am I?" problem: instead of starting every session with
 * `git status` + `git log main..HEAD` + "what was I working on?", the agent
 * (and the human) sees the answer at startup. Especially valuable for pi
 * subagents which spawn into a fresh context and would otherwise re-derive
 * branch state from scratch.
 *
 * Lifecycle:
 *   session_start          → kick off git/plan gathering in the background
 *                            (non-blocking; status/widget updates when ready).
 *   before_agent_start     → on the first user prompt only, append a
 *                            "Session brief" block to the system prompt so
 *                            the LLM has the context without re-deriving it.
 *   /brief command         → re-run gathering on demand and print the report.
 *
 * Failures are silent: a missing `main` ref, no plans dir, or `git` not on
 * PATH all degrade to "no brief shown" rather than blocking startup.
 */

import { spawn } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@mariozechner/pi-coding-agent";

// ── Types ──────────────────────────────────────────────────────────────

interface Brief {
  /** Compact one-liner for `ctx.ui.setStatus`. */
  short: string;
  /** Multi-line markdown for system-prompt injection / `/brief` output. */
  long: string;
}

interface PlanCount {
  todo: number;
  done: number;
}

// ── Module state (per session) ─────────────────────────────────────────

let cachedBrief: Brief | undefined;
let injectedThisSession = false;

// ── Entry point ────────────────────────────────────────────────────────

export default function (pi: ExtensionAPI) {
  pi.on("session_start", async (event, ctx) => {
    if (
      event.reason !== "startup" &&
      event.reason !== "new" &&
      event.reason !== "resume" &&
      event.reason !== "fork"
    ) {
      return;
    }
    cachedBrief = undefined;
    injectedThisSession = false;
    void refreshBrief(ctx);
  });

  pi.on("before_agent_start", async (event, _ctx) => {
    if (injectedThisSession || !cachedBrief) return;
    injectedThisSession = true;
    return {
      systemPrompt: `${event.systemPrompt}\n\n## Session brief\n\n${cachedBrief.long}\n`,
    };
  });

  pi.registerCommand("brief", {
    description: "Re-run and print the session brief (branch, dirty state, plans).",
    handler: async (_args, ctx) => {
      const brief = await buildBrief(ctx);
      if (!brief) {
        ctx.ui?.notify("brief: no information available", "warning");
        return;
      }
      cachedBrief = brief;
      ctx.ui?.setStatus("brief", brief.short);
      console.log(`\n## Session brief\n\n${brief.long}\n`);
      ctx.ui?.notify(brief.short, "info");
    },
  });
}

// ── Brief construction ─────────────────────────────────────────────────

/**
 * Run brief gathering in the background and update the footer when ready.
 * Detached so session startup is never blocked by git latency.
 */
async function refreshBrief(ctx: ExtensionContext): Promise<void> {
  try {
    const brief = await buildBrief(ctx);
    if (!brief) return;
    cachedBrief = brief;
    ctx.ui?.setStatus("brief", brief.short);
  } catch {
    /* silent — no brief is better than a broken one */
  }
}

/**
 * Gather repo state (branch, base diff, dirty count, plans) and assemble
 * both a one-line and multi-line summary. Returns undefined if the cwd
 * isn't a git working copy.
 */
async function buildBrief(ctx: ExtensionContext): Promise<Brief | undefined> {
  const cwd = ctx.cwd;

  const branch = await git(cwd, ["rev-parse", "--abbrev-ref", "HEAD"]);
  if (!branch) return undefined;

  const baseRef = await detectBaseRef(cwd, branch);
  const status = await git(cwd, ["status", "--short"]);
  const dirtyCount = status ? status.split("\n").filter(Boolean).length : 0;

  const commitsRaw = baseRef ? await git(cwd, ["log", "--oneline", `${baseRef}..HEAD`]) : undefined;
  const commits = commitsRaw ? commitsRaw.split("\n").filter(Boolean) : [];

  const diffStat = baseRef
    ? await git(cwd, ["diff", "--shortstat", `${baseRef}...HEAD`])
    : undefined;

  const plans = countPlans(cwd);

  const shortParts: string[] = [branch];
  if (dirtyCount > 0) shortParts.push(`${dirtyCount} dirty`);
  if (commits.length > 0) shortParts.push(`${commits.length} ahead`);
  if (plans.todo > 0) shortParts.push(`${plans.todo} plan${plans.todo === 1 ? "" : "s"}`);
  const short = shortParts.join(" · ");

  const longLines: string[] = [`Branch: \`${branch}\``];
  if (baseRef && diffStat) {
    longLines.push(
      `vs \`${baseRef}\`: ${diffStat.trim()}${commits.length > 0 ? ` (${commits.length} commits)` : ""}`,
    );
  } else if (baseRef && commits.length > 0) {
    longLines.push(`vs \`${baseRef}\`: ${commits.length} commits ahead`);
  }
  if (dirtyCount > 0) {
    longLines.push(`Working tree: ${dirtyCount} uncommitted file change(s)`);
  }
  if (commits.length > 0) {
    longLines.push("Recent commits on this branch:");
    for (const c of commits.slice(0, 5)) longLines.push(`  - ${c}`);
    if (commits.length > 5) longLines.push(`  …and ${commits.length - 5} more`);
  }
  if (plans.todo > 0 || plans.done > 0) {
    longLines.push(`Plans: ${plans.todo} todo, ${plans.done} done in \`docs/plans/\``);
  }

  return { short, long: longLines.join("\n") };
}

/**
 * Pick the first existing default branch among `main` / `master`,
 * skipping the current branch (so we don't compute "main..main").
 */
async function detectBaseRef(cwd: string, currentBranch: string): Promise<string | undefined> {
  for (const ref of ["main", "master"]) {
    if (ref === currentBranch) continue;
    const exists = await git(cwd, ["rev-parse", "--verify", "--quiet", ref]);
    if (exists) return ref;
  }
  return undefined;
}

/**
 * Count `*.json` files in `docs/plans/{todo,done}/`. Doesn't validate
 * schema — the brief is a hint, not a source of truth.
 */
function countPlans(cwd: string): PlanCount {
  const todoDir = join(cwd, "docs/plans/todo");
  const doneDir = join(cwd, "docs/plans/done");
  const count = (dir: string): number => {
    if (!existsSync(dir)) return 0;
    try {
      return readdirSync(dir).filter((f) => f.endsWith(".json")).length;
    } catch {
      return 0;
    }
  };
  return { todo: count(todoDir), done: count(doneDir) };
}

/**
 * Run `git <args>` in `cwd`, returning trimmed stdout on success or
 * undefined on any failure (non-zero exit, spawn error, timeout, signal).
 * Capped at 3 seconds so a hung git never delays session start.
 */
function git(cwd: string, args: string[], timeoutMs = 3000): Promise<string | undefined> {
  return new Promise((resolve) => {
    let proc: ReturnType<typeof spawn>;
    try {
      proc = spawn("git", args, { cwd, stdio: ["ignore", "pipe", "ignore"] });
    } catch {
      resolve(undefined);
      return;
    }
    let stdout = "";
    let settled = false;
    const settle = (value: string | undefined) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(value);
    };
    const timer = setTimeout(() => {
      proc.kill("SIGKILL");
      settle(undefined);
    }, timeoutMs);
    proc.stdout?.on("data", (d) => {
      stdout += d.toString();
    });
    proc.on("error", () => settle(undefined));
    proc.on("close", (code) => settle(code === 0 ? stdout.trim() : undefined));
  });
}
