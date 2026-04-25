// scripts/bench-pack-vfs.ts
//
// Benchmark script comparing OsFs vs GitPackVfs cold-cache performance.
//
// Usage:
//   bun scripts/bench-pack-vfs.ts <repo-root> [--runs N]
//
// Runs `soll affected --no-cache` with and without --experimental-pack-reads,
// capturing the timing output. Deletes the soll cache between runs to force
// cold-cache behavior. Reports median wall-clock and factsParallelMs.

import { parseArgs } from "util";
import { execSync, type ExecSyncOptions } from "child_process";
import { existsSync, rmSync } from "fs";
import { join } from "path";

const { values, positionals } = parseArgs({
  args: Bun.argv.slice(2),
  options: {
    runs: { type: "string", default: "5" },
    help: { type: "boolean", default: false },
  },
  allowPositionals: true,
  strict: true,
});

if (values.help || positionals.length === 0) {
  console.log(`Usage: bun scripts/bench-pack-vfs.ts <repo-root> [--runs N]

Benchmarks soll cold-cache performance with and without pack reads.
Deletes the soll cache between each run to force full parsing.`);
  process.exit(0);
}

const repoRoot = positionals[0];
const runs = parseInt(values.runs!, 10);

/** Path to the soll cache directory. */
function cachePath(root: string): string {
  return join(root, ".git", "soll");
}

/** Delete the soll cache to force a cold-cache run. */
function clearCache(root: string): void {
  const p = cachePath(root);
  if (existsSync(p)) {
    rmSync(p, { recursive: true, force: true });
  }
}

interface RunResult {
  wallMs: number;
  parseParallelMs: number | null;
  tier1: number | null;
  tier2: number | null;
  misses: number | null;
}

/** Locate the soll binary — prefer release build, fall back to debug. */
function findSollBinary(): string {
  const scriptDir = import.meta.dir;
  const repoRoot = join(scriptDir, "..");
  const release = join(repoRoot, "target", "release", "soll");
  if (existsSync(release)) return release;
  const debug = join(repoRoot, "target", "debug", "soll");
  if (existsSync(debug)) return debug;
  throw new Error("soll binary not found — run `cargo build --release --bin soll` first");
}

const sollBin = findSollBinary();

/** Run soll and extract timing from the profile output. */
function runSoll(root: string, packReads: boolean): RunResult {
  const flag = packReads ? "--experimental-pack-reads" : "";
  const cmd = `${sollBin} affected --no-cache ${flag} 2>&1`;
  const opts: ExecSyncOptions = { cwd: root, encoding: "utf-8", maxBuffer: 50 * 1024 * 1024 };

  const start = performance.now();
  const output = execSync(cmd, opts) as unknown as string;
  const wallMs = performance.now() - start;

  // Try to extract timing from JSON output.
  let parseParallelMs: number | null = null;
  let tier1: number | null = null;
  let tier2: number | null = null;
  let misses: number | null = null;
  try {
    const json = JSON.parse(output);
    const timing = json.timing;
    if (timing) {
      parseParallelMs = timing.factsParallelMs ?? null;
      const cache = timing.factsCache;
      if (cache) {
        tier1 = cache.tier1Hits ?? null;
        tier2 = cache.tier2Hits ?? null;
        misses = cache.misses ?? null;
      }
    }
  } catch {
    // Timing not available in output format — use wall clock only.
  }

  return { wallMs, parseParallelMs, tier1, tier2, misses };
}

function median(arr: number[]): number {
  const sorted = [...arr].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 !== 0 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

console.log(`Benchmarking pack VFS experiment`);
console.log(`  repo:  ${repoRoot}`);
console.log(`  runs:  ${runs}`);
console.log();

const osResults: RunResult[] = [];
const packResults: RunResult[] = [];

for (let i = 0; i < runs; i++) {
  // OsFs run
  clearCache(repoRoot);
  console.log(`  OsFs run ${i + 1}/${runs}...`);
  osResults.push(runSoll(repoRoot, false));

  // PackVfs run
  clearCache(repoRoot);
  console.log(`  PackVfs run ${i + 1}/${runs}...`);
  packResults.push(runSoll(repoRoot, true));
}

console.log();
console.log("Results (median):");
console.log("─".repeat(60));

const osWall = median(osResults.map((r) => r.wallMs));
const packWall = median(packResults.map((r) => r.wallMs));
const wallDelta = ((packWall - osWall) / osWall) * 100;

console.log(
  `  Wall clock:     OsFs ${osWall.toFixed(0)}ms  |  PackVfs ${packWall.toFixed(0)}ms  (${wallDelta > 0 ? "+" : ""}${wallDelta.toFixed(1)}%)`,
);

const osParse = osResults.map((r) => r.parseParallelMs).filter((v): v is number => v !== null);
const packParse = packResults.map((r) => r.parseParallelMs).filter((v): v is number => v !== null);
if (osParse.length > 0 && packParse.length > 0) {
  const osP = median(osParse);
  const packP = median(packParse);
  const parseDelta = ((packP - osP) / osP) * 100;
  console.log(
    `  factsParallel:  OsFs ${osP.toFixed(0)}ms  |  PackVfs ${packP.toFixed(0)}ms  (${parseDelta > 0 ? "+" : ""}${parseDelta.toFixed(1)}%)`,
  );
}

const lastOs = osResults[osResults.length - 1];
const lastPack = packResults[packResults.length - 1];
if (lastOs.misses !== null) {
  console.log(`  OsFs tiers:     t1=${lastOs.tier1}  t2=${lastOs.tier2}  miss=${lastOs.misses}`);
}
if (lastPack.misses !== null) {
  console.log(
    `  PackVfs tiers:  t1=${lastPack.tier1}  t2=${lastPack.tier2}  miss=${lastPack.misses}`,
  );
}

console.log();
if (wallDelta < -15) {
  console.log("HYPOTHESIS SUPPORTED: >15% improvement with pack reads.");
} else if (wallDelta > 5) {
  console.log("HYPOTHESIS REJECTED: pack reads are slower than disk reads.");
} else {
  console.log("INCONCLUSIVE: difference is within noise range.");
}
