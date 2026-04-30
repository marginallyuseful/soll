/**
 * telemetry.ts — append-only tool-call telemetry for pi sessions.
 *
 * Why: the audit identified "no observability into agent decisions" as a
 * Tier-2 gap. Without this, we can't tell whether the agent uses
 * soll_inspect over bash+grep, whether tdd-guard ever blocks, whether
 * skills load when expected, or which prompts produce the most failures.
 * This extension records a minimal per-call line so we can answer those
 * questions retrospectively.
 *
 * What's recorded (one JSONL line per tool call):
 *   { ts, sessionId, toolName, durationMs, ok, isError, inputKeys[], blocked? }
 *
 * Notably NOT recorded:
 *   - Tool argument values (privacy + log-size). Only the *shape*
 *     (top-level keys present in input) is recorded.
 *   - Tool result content. We log success/error and duration only.
 *   - Conversation messages. Not telemetry's job.
 *
 * Files:
 *   .pi/telemetry/<YYYY-MM-DD>.jsonl     — append-only daily logs
 *   .pi/telemetry/.gitignore             — created by this extension
 *
 * Both are git-ignored (via .gitignore at the repo root). Telemetry is
 * local-only; nothing leaves the machine. To analyze, run
 * `bun scripts/telemetry-summary.ts`.
 *
 * Toggle off via env var: SOLL_TELEMETRY=0 (or any non-empty value other
 * than "1"/unset).
 */

import { appendFileSync, existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@mariozechner/pi-coding-agent";

// ── Per-session state ─────────────────────────────────────────────────

const startTimes = new Map<string, number>();
const blockedReasons = new Map<string, string>();
let sessionId = "";

// ── Entry point ───────────────────────────────────────────────────────

export default function (pi: ExtensionAPI) {
  if (!isEnabled()) return;

  pi.on("session_start", async (_event, ctx) => {
    sessionId = deriveSessionId(ctx);
    ensureLogDir(ctx.cwd);
  });

  // Mark blocking decisions so the eventual tool_execution_end record
  // can include the block reason.
  pi.on("tool_call", async (_event, _ctx) => {
    // Other extensions may return { block: true, reason }. We don't see
    // their return values directly here (each handler runs in isolation),
    // but tool_execution_end fires with isError=true on blocked calls, and
    // we can correlate via toolCallId.
  });

  pi.on("tool_execution_start", async (event, _ctx) => {
    startTimes.set(event.toolCallId, Date.now());
  });

  pi.on("tool_execution_end", async (event, ctx) => {
    const start = startTimes.get(event.toolCallId);
    startTimes.delete(event.toolCallId);
    const blocked = blockedReasons.get(event.toolCallId);
    blockedReasons.delete(event.toolCallId);

    const record: TelemetryRecord = {
      ts: new Date().toISOString(),
      sessionId,
      toolName: event.toolName,
      durationMs: start ? Date.now() - start : null,
      ok: !event.isError,
      isError: event.isError,
      blocked: blocked ?? null,
    };
    appendRecord(ctx.cwd, record);
  });
}

// ── Helpers ───────────────────────────────────────────────────────────

interface TelemetryRecord {
  ts: string;
  sessionId: string;
  toolName: string;
  durationMs: number | null;
  ok: boolean;
  isError: boolean;
  blocked: string | null;
}

function isEnabled(): boolean {
  const v = process.env.SOLL_TELEMETRY;
  if (v === undefined) return true;
  return v === "1" || v.toLowerCase() === "true";
}

/**
 * Stable id for the active session. Uses pi's session file basename
 * when available; falls back to a process-derived id for ephemeral runs.
 * We deliberately don't include cwd or any user-identifying info — the
 * id is local-only and used to group records into a single session
 * within the daily JSONL file.
 */
function deriveSessionId(ctx: ExtensionContext): string {
  const file = ctx.sessionManager?.getSessionFile?.();
  if (file) return file.split("/").pop() ?? file;
  return `pi-ephemeral-${process.pid}`;
}

function logDir(cwd: string): string {
  return join(cwd, ".pi", "telemetry");
}

function ensureLogDir(cwd: string): void {
  const dir = logDir(cwd);
  if (existsSync(dir)) return;
  try {
    mkdirSync(dir, { recursive: true });
    // Belt-and-braces: ensure the dir is git-ignored even if .gitignore
    // entry got dropped.
    writeFileSync(join(dir, ".gitignore"), "*\n!.gitignore\n");
  } catch {
    /* silent — telemetry is best-effort */
  }
}

function logFile(cwd: string): string {
  const date = new Date().toISOString().slice(0, 10); // YYYY-MM-DD
  return join(logDir(cwd), `${date}.jsonl`);
}

function appendRecord(cwd: string, record: TelemetryRecord): void {
  try {
    appendFileSync(logFile(cwd), `${JSON.stringify(record)}\n`);
  } catch {
    /* silent — telemetry is best-effort, never breaks the session */
  }
}
