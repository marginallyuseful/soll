#!/usr/bin/env bun
/**
 * check-hooks-parity.ts — verify Claude Code hooks have a pi extension counterpart.
 *
 * Compares the (phase, matcher, command) triples declared in `.claude/hooks.json`
 * against the handlers in `.pi/extensions/hooks.ts`. Exits 0 on parity, 1 with a
 * diff report on missing coverage.
 *
 * Why this check exists
 * ─────────────────────
 * #93 ported every Claude hook to a pi extension event. The two sides will
 * naturally drift over time as hooks are added or removed. Without a check,
 * a contributor adding a `.claude/hooks.json` entry has no signal that the
 * pi side needs an update — and vice versa. This script fails CI if drift
 * is detected.
 *
 * What is and isn't checked
 * ─────────────────────────
 * Checked (must hold):
 *   1. Every Claude phase used (PreToolUse, PostToolUse, Stop) maps to a
 *      `pi.on(<event>, ...)` call in the extension. Mapping table below.
 *   2. Every Claude `command` referenced in any hook is also referenced in
 *      `.pi/extensions/hooks.ts` (by binary name or script basename).
 *
 * Not checked (best-effort, manual):
 *   - The exact matcher logic (Write|Edit|MultiEdit|TodoWrite) — the pi side
 *     uses Set membership against pi's lowercase tool names which is a
 *     different shape. A textual diff would be more noise than signal.
 *   - Behavior parity (does the pi handler do the same thing as the script?).
 *     Caught by `/test-hooks` smoke command and integration tests, not here.
 *
 * Output
 * ──────
 * On success: one-line "OK: N hooks with parity".
 * On failure: "MISSING:" header followed by the unmatched (phase, command)
 *             tuples, plus the suggested grep target in the pi extension.
 *
 * Usage
 * ─────
 *   bun scripts/check-hooks-parity.ts            # check
 *   bun scripts/check-hooks-parity.ts --json     # machine-readable
 */

import { existsSync, readFileSync } from "node:fs";

// ── Phase → pi event mapping ──────────────────────────────────────────

/**
 * Each Claude hook phase maps to a pi event. Extending: add a new entry
 * here when pi adds support for an additional Claude phase (or vice versa).
 *
 * `EnterWorktree` deliberately maps to `session_start` (best-effort, not
 * a 1-1 because pi has no native worktree event). Marked optional so its
 * absence isn't flagged.
 */
const PHASE_TO_PI_EVENT: Record<string, { event: string; required: boolean }> = {
  PreToolUse: { event: "tool_call", required: true },
  PostToolUse: { event: "tool_result", required: true },
  Stop: { event: "agent_end", required: true },
  EnterWorktree: { event: "session_start", required: false },
};

// ── Types ─────────────────────────────────────────────────────────────

interface ClaudeHookCmd {
  type: string;
  command: string;
  timeout?: number;
}

interface ClaudeHookEntry {
  matcher?: string;
  hooks: ClaudeHookCmd[];
}

interface ClaudeHooksFile {
  hooks: Record<string, ClaudeHookEntry[]>;
}

interface Triple {
  phase: string;
  matcher: string;
  command: string;
  /** Best-guess "needle" for grepping the pi extension (binary or script basename). */
  needle: string;
}

// ── Loaders ───────────────────────────────────────────────────────────

const CLAUDE_HOOKS = ".claude/hooks.json";
const PI_HOOKS = ".pi/extensions/hooks.ts";

function loadClaudeTriples(): Triple[] {
  if (!existsSync(CLAUDE_HOOKS)) {
    console.error(`${CLAUDE_HOOKS} not found`);
    process.exit(2);
  }
  const data = JSON.parse(readFileSync(CLAUDE_HOOKS, "utf8")) as ClaudeHooksFile;
  const out: Triple[] = [];
  for (const [phase, entries] of Object.entries(data.hooks ?? {})) {
    for (const entry of entries) {
      const matcher = entry.matcher ?? "(any)";
      for (const hook of entry.hooks ?? []) {
        out.push({
          phase,
          matcher,
          command: hook.command,
          needle: extractNeedle(hook.command),
        });
      }
    }
  }
  return out;
}

/**
 * Extract the meaningful identifier from a hook command so we can grep
 * for it in the pi extension. Examples:
 *   "tdd-guard"                                        → "tdd-guard"
 *   "deno run --allow-read .claude/scripts/no-todo-comments.ts"
 *                                                       → "no-todo-comments.ts"
 *   "bun .claude/scripts/format-on-write.ts"           → "format-on-write.ts"
 *   "bash .claude/scripts/check-lockfile.sh"           → "check-lockfile.sh"
 *   "cargo fmt"                                        → "cargo fmt"
 *   "bun run format"                                   → "bun run format"
 */
function extractNeedle(command: string): string {
  // First, look for any path ending in .ts/.sh/.js — the most specific signal.
  const scriptMatch = command.match(/[\w./-]+\.(?:ts|sh|js|mjs)/);
  if (scriptMatch) return scriptMatch[0].split("/").pop() ?? scriptMatch[0];
  // Otherwise, take the first non-flag token.
  const tokens = command.split(/\s+/).filter((t) => !t.startsWith("-"));
  if (tokens.length === 1) return tokens[0];
  if (tokens.length >= 2) return tokens.slice(0, 2).join(" ");
  return command;
}

function loadPiText(): string {
  if (!existsSync(PI_HOOKS)) {
    console.error(`${PI_HOOKS} not found`);
    process.exit(2);
  }
  return readFileSync(PI_HOOKS, "utf8");
}

// ── Checks ────────────────────────────────────────────────────────────

interface CheckResult {
  ok: boolean;
  matched: Triple[];
  missingEvents: Array<{ phase: string; event: string }>;
  missingCommands: Triple[];
}

function check(triples: Triple[], piText: string): CheckResult {
  const matched: Triple[] = [];
  const missingEvents: Array<{ phase: string; event: string }> = [];
  const missingCommands: Triple[] = [];

  // 1. For each phase used, confirm pi.on(<event>) is registered.
  const phasesUsed = new Set(triples.map((t) => t.phase));
  for (const phase of phasesUsed) {
    const map = PHASE_TO_PI_EVENT[phase];
    if (!map) {
      // Unknown phase — flag it as missing so the table gets updated.
      missingEvents.push({ phase, event: "(no mapping)" });
      continue;
    }
    if (!map.required) continue;
    const pattern = new RegExp(`pi\\.on\\(\\s*['"\`]${map.event}['"\`]`);
    if (!pattern.test(piText)) {
      missingEvents.push({ phase, event: map.event });
    }
  }

  // 2. For each command, confirm its needle appears somewhere in pi text.
  for (const triple of triples) {
    if (piText.includes(triple.needle)) matched.push(triple);
    else missingCommands.push(triple);
  }

  return {
    ok: missingEvents.length === 0 && missingCommands.length === 0,
    matched,
    missingEvents,
    missingCommands,
  };
}

// ── Output ────────────────────────────────────────────────────────────

function reportText(result: CheckResult, totalTriples: number): void {
  if (result.ok) {
    console.log(`OK: ${totalTriples} Claude hook(s) have parity in ${PI_HOOKS}`);
    return;
  }
  console.error(`FAIL: parity gap between ${CLAUDE_HOOKS} and ${PI_HOOKS}`);
  console.error("");
  if (result.missingEvents.length > 0) {
    console.error("Missing pi.on() registrations:");
    for (const m of result.missingEvents) {
      console.error(`  - phase=${m.phase} expected pi.on("${m.event}", ...)`);
    }
    console.error("");
  }
  if (result.missingCommands.length > 0) {
    console.error("Claude hook commands with no pi extension counterpart:");
    for (const t of result.missingCommands) {
      console.error(`  - phase=${t.phase} matcher=${t.matcher} command=${t.command}`);
      console.error(`    expected reference to "${t.needle}" in ${PI_HOOKS}`);
    }
    console.error("");
  }
  console.error("Either port the new Claude hook to .pi/extensions/hooks.ts, or");
  console.error("remove the Claude hook if it's intentionally Claude-Code-specific.");
}

// ── Main ──────────────────────────────────────────────────────────────

function main(): void {
  const json = process.argv.includes("--json");
  const triples = loadClaudeTriples();
  const piText = loadPiText();
  const result = check(triples, piText);
  if (json) {
    console.log(JSON.stringify(result, null, 2));
  } else {
    reportText(result, triples.length);
  }
  process.exit(result.ok ? 0 : 1);
}

main();
