/**
 * Decision logic for the `perf-gate` CI job.
 *
 * Kept free of I/O so the thresholds can be unit-tested. The gate compares
 * the median wall time of `soll affected` for the PR binary against the
 * median for the base binary measured on the same runner, and against an
 * absolute budget scaled by how slow the runner is.
 */

/** Thresholds for the gate. All times are milliseconds. */
export interface Thresholds {
  /** Budget for one `soll affected` run on the reference machine. */
  budgetMs: number;
  /** Median of the base binary on the reference machine; the runner factor is measured against it. */
  referenceMs: number;
  /** A PR fails the relative check only when it is slower than main by more than this percentage... */
  relativePct: number;
  /** ...and by more than this many milliseconds. */
  relativeMs: number;
}

/** Budget and relative limits agreed for the gate; `referenceMs` comes from the fixture file. */
export const DEFAULT_THRESHOLDS: Thresholds = {
  budgetMs: 500,
  referenceMs: 0,
  relativePct: 10,
  relativeMs: 30,
};

/** Outcome of one gate evaluation. */
export interface GateResult {
  mainMs: number;
  prMs: number;
  deltaMs: number;
  deltaPct: number;
  factor: number;
  budgetMs: number;
  relativeFail: boolean;
  absoluteFail: boolean;
  pass: boolean;
  thresholds: Thresholds;
}

/** Median of a list; averages the middle pair for even lengths. Does not mutate the input. */
export function median(values: readonly number[]): number {
  if (values.length === 0) throw new Error("median of an empty list");
  const sorted = [...values].sort((a, b) => a - b);
  const mid = sorted.length >> 1;
  return sorted.length % 2 === 1 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

/** How much slower the runner is than the reference machine, from base-binary runs. Never below 1. */
export function runnerFactor(runnerMainMs: number, referenceMs: number): number {
  if (referenceMs <= 0) return 1;
  return Math.max(1, runnerMainMs / referenceMs);
}

/**
 * Apply the relative and absolute checks to the two medians.
 *
 * `factor` replaces the runner factor that is measured from `mainMs`. A series
 * whose base binary is slower on purpose passes the factor of the committed series.
 */
export function evaluate(
  mainMs: number,
  prMs: number,
  thresholds: Thresholds,
  factor: number = runnerFactor(mainMs, thresholds.referenceMs),
): GateResult {
  const budgetMs = thresholds.budgetMs * factor;
  const deltaMs = prMs - mainMs;
  const deltaPct = mainMs > 0 ? (deltaMs / mainMs) * 100 : 0;
  const relativeFail =
    prMs > mainMs * (1 + thresholds.relativePct / 100) && deltaMs > thresholds.relativeMs;
  const absoluteFail = prMs > budgetMs;
  return {
    mainMs,
    prMs,
    deltaMs,
    deltaPct,
    factor,
    budgetMs,
    relativeFail,
    absoluteFail,
    pass: !relativeFail && !absoluteFail,
    thresholds,
  };
}

/** Raw measurements and fixture identity shown under the table. */
export interface SummaryContext {
  mainRuns: readonly number[];
  prRuns: readonly number[];
  file: string;
  commit: string;
  /** Names the series in the heading, for example `uncommitted edit`. */
  series?: string;
  factorNote?: string;
}

const ms = (v: number): string => `${v.toFixed(1)} ms`;
const signed = (v: number): string => `${v >= 0 ? "+" : ""}${v.toFixed(1)}`;

/** Markdown for the job summary: the main / PR / delta / budget table plus the evidence behind it. */
export function renderSummary(result: GateResult, ctx: SummaryContext): string {
  const t = result.thresholds;
  const verdict = result.pass ? "PASS" : "FAIL";
  const lines = [
    `## perf-gate: \`soll affected\` median wall time${ctx.series ? ` (${ctx.series})` : ""}`,
    "",
    "| main | PR | delta | budget | result |",
    "| ---: | ---: | ---: | ---: | :--- |",
    `| ${ms(result.mainMs)} | ${ms(result.prMs)} | ${signed(result.deltaMs)} ms (${signed(result.deltaPct)} %) | ${ms(result.budgetMs)} | ${verdict} |`,
    "",
    ctx.factorNote ??
      `- runner factor: ${result.factor.toFixed(2)} (main median ${ms(result.mainMs)} on this runner / reference ${ms(t.referenceMs)}, minimum 1)`,
    `- absolute budget: ${t.budgetMs} ms x ${result.factor.toFixed(2)} = ${ms(result.budgetMs)}: ${result.absoluteFail ? "exceeded" : "ok"}`,
    `- relative limit: PR must not exceed main by more than ${t.relativePct} % and ${t.relativeMs} ms: ${result.relativeFail ? "exceeded" : "ok"}`,
    `- changed file: \`${ctx.file}\` in fixture commit \`${ctx.commit}\``,
    `- main runs (ms): ${ctx.mainRuns.map((v) => v.toFixed(1)).join(", ")}`,
    `- PR runs (ms): ${ctx.prRuns.map((v) => v.toFixed(1)).join(", ")}`,
    "",
  ];
  return lines.join("\n");
}
