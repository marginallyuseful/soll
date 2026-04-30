/**
 * Context budget extension — surfaces token-window usage in the footer
 * and proactively warns before the model has to compact mid-task.
 *
 * Uses pi's built-in `ctx.getContextUsage()` (which returns
 * `{ tokens, contextWindow, percent }` based on the last assistant usage
 * plus an estimate of trailing messages) and updates the status line
 * after every turn so the human and the agent both see how much budget
 * is left.
 *
 * Threshold-based notifications fire only on the *transition* into a new
 * band — not every turn — so a long session at 80% doesn't spam the
 * notification feed:
 *
 *   ≥ 75%  →  info  ("context: 75% (150k/200k) — consider /compact soon")
 *   ≥ 85%  →  warning ("context: 85% — /compact recommended")
 *   ≥ 95%  →  error ("context: 95% — auto-compaction imminent")
 *
 * No-op in print/JSON modes (no UI), in sessions where usage is unknown,
 * or for any model whose context window pi can't determine.
 */

import type { ExtensionAPI, ExtensionContext } from "@mariozechner/pi-coding-agent";

// ── Configuration ──────────────────────────────────────────────────────

interface Threshold {
  /** Percentage (0-1) at which this band activates. */
  at: number;
  /** Notification severity. */
  level: "info" | "warning" | "error";
  /** Message body. The numeric percent and tokens are appended automatically. */
  message: string;
}

const THRESHOLDS: Threshold[] = [
  { at: 0.75, level: "info", message: "context budget at 75% — consider /compact soon" },
  { at: 0.85, level: "warning", message: "context budget at 85% — /compact recommended" },
  { at: 0.95, level: "error", message: "context budget at 95% — auto-compaction imminent" },
];

// ── Per-session state ──────────────────────────────────────────────────

/** Highest threshold band already announced for the current session. */
let lastBandIndex = -1;

// ── Entry point ────────────────────────────────────────────────────────

export default function (pi: ExtensionAPI) {
  pi.on("session_start", async (_event, ctx) => {
    lastBandIndex = -1;
    updateStatus(ctx);
  });

  pi.on("turn_end", async (_event, ctx) => {
    updateStatus(ctx);
    maybeNotifyThreshold(ctx);
  });

  pi.registerCommand("budget", {
    description: "Print the current context budget (tokens used, window size, percentage).",
    handler: async (_args, ctx) => {
      const usage = ctx.getContextUsage();
      if (!usage) {
        ctx.ui?.notify("budget: usage unknown for this model/session", "warning");
        return;
      }
      const line = formatBudget(usage);
      console.log(line);
      ctx.ui?.notify(line, "info");
    },
  });
}

// ── Helpers ────────────────────────────────────────────────────────────

interface MaybeUsage {
  tokens: number | null;
  contextWindow: number;
  percent: number | null;
}

/**
 * Update the persistent footer status with the current budget. Cleared
 * when usage is unknown so we don't display a stale value.
 */
function updateStatus(ctx: ExtensionContext): void {
  const usage = ctx.getContextUsage() as MaybeUsage | undefined;
  if (!usage || usage.tokens === null || usage.percent === null) {
    ctx.ui?.setStatus("ctx", undefined);
    return;
  }
  ctx.ui?.setStatus("ctx", formatBudget(usage));
}

/**
 * Notify on transition into a higher threshold band. Crossing back down
 * (after compaction) doesn't reset the band index, so we don't re-warn
 * unnecessarily — but `session_start` does reset, so a fresh session
 * gets fresh thresholds.
 */
function maybeNotifyThreshold(ctx: ExtensionContext): void {
  const usage = ctx.getContextUsage() as MaybeUsage | undefined;
  if (!usage || usage.percent === null) return;

  const fraction = usage.percent / 100;
  // Find the highest band the current usage triggers.
  let band = -1;
  for (let i = 0; i < THRESHOLDS.length; i++) {
    if (fraction >= THRESHOLDS[i].at) band = i;
  }
  if (band <= lastBandIndex) return;
  lastBandIndex = band;

  const t = THRESHOLDS[band];
  ctx.ui?.notify(`${t.message} (${formatBudget(usage)})`, t.level);
}

/** Format usage as "12.3k/200k (6%)". Compact, fits in a status cell. */
function formatBudget(usage: MaybeUsage): string {
  const window = formatTokens(usage.contextWindow);
  if (usage.tokens === null || usage.percent === null) {
    return `ctx ?/${window}`;
  }
  return `ctx ${formatTokens(usage.tokens)}/${window} (${Math.round(usage.percent)}%)`;
}

/** Human-friendly token formatting: 1234 → "1.2k", 1_500_000 → "1.5M". */
function formatTokens(n: number): string {
  if (n < 1000) return `${n}`;
  if (n < 10_000) return `${(n / 1000).toFixed(1)}k`;
  if (n < 1_000_000) return `${Math.round(n / 1000)}k`;
  return `${(n / 1_000_000).toFixed(1)}M`;
}
