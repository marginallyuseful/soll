#!/usr/bin/env bun
/**
 * Benchmark: getGraph vs getFileFacts.
 *
 * Builds a Soll instance once against the current workspace, then times:
 *   - getFileFacts(['<sample-file>']) — single-file query (cold + warm)
 *   - getGraph()                       — full-graph query (cold + warm)
 *   - getGraph(['<sample-file>'])      — full-graph query with the sample
 *                                        as a force-included extra
 *
 * Each timed block runs `WARMUP` warmups followed by `SAMPLES` measured
 * iterations; reports min/median/p95/max wall-clock plus the JSON-encoded
 * payload size.
 *
 * Usage:
 *   bun run scripts/bench-getgraph.ts [sampleFile]
 *
 * `sampleFile` defaults to `crates/napi/src/index.ts` (a file we know is
 * tracked and has both relative and external imports).
 *
 * Prerequisites:
 *   - native addon built: `bun run --filter @marginallyuseful/soll-native build`
 */

// Imported by relative path because the script lives at workspace root
// rather than inside a package that depends on @marginallyuseful/soll-native.
import { Soll, getGitRoot } from "../crates/napi/dist/index.js";

const WARMUP = 3;
const SAMPLES = 20;

interface TimingStats {
  label: string;
  minMs: number;
  medianMs: number;
  p95Ms: number;
  maxMs: number;
  payloadBytes: number;
  payloadKb: number;
  resultLen: number;
}

function pct(sorted: number[], p: number): number {
  const idx = Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length));
  return sorted[idx];
}

function bench(label: string, fn: () => unknown): TimingStats {
  // Warmups (not measured).
  for (let i = 0; i < WARMUP; i++) fn();

  let lastResult: unknown = null;
  const samples: number[] = [];
  for (let i = 0; i < SAMPLES; i++) {
    const start = performance.now();
    lastResult = fn();
    samples.push(performance.now() - start);
  }
  samples.sort((a, b) => a - b);

  const payloadBytes = Buffer.byteLength(JSON.stringify(lastResult));
  const resultLen = Array.isArray(lastResult) ? lastResult.length : 0;

  return {
    label,
    minMs: samples[0],
    medianMs: pct(samples, 50),
    p95Ms: pct(samples, 95),
    maxMs: samples[samples.length - 1],
    payloadBytes,
    payloadKb: payloadBytes / 1024,
    resultLen,
  };
}

function fmt(stats: TimingStats): string {
  return [
    stats.label.padEnd(36),
    `min ${stats.minMs.toFixed(2).padStart(7)}ms`,
    `med ${stats.medianMs.toFixed(2).padStart(7)}ms`,
    `p95 ${stats.p95Ms.toFixed(2).padStart(7)}ms`,
    `max ${stats.maxMs.toFixed(2).padStart(7)}ms`,
    `payload ${stats.payloadKb.toFixed(1).padStart(8)}KB`,
    `entries ${String(stats.resultLen).padStart(5)}`,
  ].join("  ");
}

const sampleFile = process.argv[2] ?? "crates/napi/src/index.ts";

const root = getGitRoot();
console.error(`workspace root: ${root}`);
console.error(`sample file:    ${sampleFile}`);
console.error(`warmup:         ${WARMUP} iters`);
console.error(`samples:        ${SAMPLES} iters`);
console.error("");

console.error("building Soll instance...");
const buildStart = performance.now();
const soll = new Soll({
  root,
  include: [],
  enable: ["file-relative", "tsconfig-paths", "workspaces", "package-manager"],
});
const buildMs = performance.now() - buildStart;
console.error(`build:          ${buildMs.toFixed(1)}ms (${soll.graph.fileCount} files, ${soll.graph.edgeCount} edges)`);
console.error("");

const sampleFiles = [sampleFile];

const results: TimingStats[] = [
  bench(`getFileFacts([${sampleFile}])`, () => soll.getFileFacts(sampleFiles)),
  bench(`getGraph()`, () => soll.getGraph()),
  bench(`getGraph([${sampleFile}])`, () => soll.getGraph(sampleFiles)),
];

console.log("");
for (const r of results) console.log(fmt(r));
console.log("");

// Single-file lookup ratio (the most relevant comparison for editor tooling).
const ff = results[0];
const gg = results[1];
console.error(
  `getGraph()/getFileFacts ratio: median ${(gg.medianMs / ff.medianMs).toFixed(1)}x slower, ` +
    `payload ${(gg.payloadKb / ff.payloadKb).toFixed(0)}x larger`,
);
