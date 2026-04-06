#!/usr/bin/env -S deno run --allow-all
/**
 * Benchmark: core-only pipeline vs full pipeline.
 *
 * Compares wall-clock time of `filescope affected --base HEAD~1 --core-only`
 * against `filescope affected --base HEAD~1` (with default provisions)
 * on one or more git repositories.
 *
 * Usage:
 *   deno run --allow-all scripts/bench-core-vs-full.ts [repo_path ...]
 *
 * If no repo paths are given, runs on the current repository.
 *
 * Prerequisites:
 *   - `filescope` binary built: `cargo build --release -p filescope-cli`
 */

interface RunResult {
  totalMs: number;
  nodeCount: number;
  edgeCount: number;
  ok: boolean;
}

async function runFilescope(
  binaryPath: string,
  repoPath: string,
  extraArgs: string[],
): Promise<RunResult> {
  const cmd = new Deno.Command(binaryPath, {
    args: ["affected", "--base", "HEAD~1", ...extraArgs],
    cwd: repoPath,
    stdout: "piped",
    stderr: "piped",
  });

  const result = await cmd.output();
  const stdout = new TextDecoder().decode(result.stdout);

  try {
    const json = JSON.parse(stdout);
    return {
      totalMs: json.timing?.totalMs ?? 0,
      nodeCount: json.data?.nodeCount ?? 0,
      edgeCount: json.data?.edgeCount ?? 0,
      ok: json.ok ?? false,
    };
  } catch {
    console.error("Failed to parse output:", stdout.substring(0, 200));
    return { totalMs: 0, nodeCount: 0, edgeCount: 0, ok: false };
  }
}

async function findBinary(): Promise<string> {
  // Try release build first, then debug.
  const scriptDir = new URL(".", import.meta.url).pathname;
  const projectRoot = scriptDir.replace(/\/scripts\/$/, "");

  for (const profile of ["release", "debug"]) {
    const path = `${projectRoot}/target/${profile}/filescope`;
    try {
      await Deno.stat(path);
      return path;
    } catch {
      // Try next.
    }
  }

  // Fall back to PATH.
  return "filescope";
}

async function benchmark(
  binary: string,
  repoPath: string,
  warmupRuns: number,
  benchRuns: number,
): Promise<void> {
  console.log(`\n--- Benchmarking: ${repoPath} ---`);

  // Warmup.
  for (let i = 0; i < warmupRuns; i++) {
    await runFilescope(binary, repoPath, []);
    await runFilescope(binary, repoPath, ["--core-only"]);
  }

  // Bench: core-only.
  const coreTimes: number[] = [];
  for (let i = 0; i < benchRuns; i++) {
    const r = await runFilescope(binary, repoPath, ["--core-only"]);
    if (r.ok) {
      coreTimes.push(r.totalMs);
    }
  }

  // Bench: full pipeline (default config).
  const fullTimes: number[] = [];
  let lastFull: RunResult | null = null;
  for (let i = 0; i < benchRuns; i++) {
    const r = await runFilescope(binary, repoPath, []);
    if (r.ok) {
      fullTimes.push(r.totalMs);
      lastFull = r;
    }
  }

  if (coreTimes.length === 0 || fullTimes.length === 0) {
    console.log("  (no valid results — skipping)");
    return;
  }

  const coreAvg = coreTimes.reduce((a, b) => a + b, 0) / coreTimes.length;
  const fullAvg = fullTimes.reduce((a, b) => a + b, 0) / fullTimes.length;
  const coreMin = Math.min(...coreTimes);
  const fullMin = Math.min(...fullTimes);
  const speedup = fullAvg > 0 ? ((fullAvg - coreAvg) / fullAvg) * 100 : 0;

  console.log(`  Graph: ${lastFull!.nodeCount} files, ${lastFull!.edgeCount} edges`);
  console.log(`  Core-only: avg=${coreAvg.toFixed(0)}ms, min=${coreMin}ms (${benchRuns} runs)`);
  console.log(`  Full:      avg=${fullAvg.toFixed(0)}ms, min=${fullMin}ms (${benchRuns} runs)`);
  console.log(`  Speedup:   ${speedup.toFixed(1)}% faster with --core-only`);
}

// --- Main ---

const binary = await findBinary();
console.log(`Using binary: ${binary}`);

const repos = Deno.args.length > 0
  ? Deno.args
  : [Deno.cwd()];

const warmup = 1;
const runs = 3;

console.log(`Warmup: ${warmup}, Bench runs: ${runs}`);

for (const repo of repos) {
  try {
    await benchmark(binary, repo, warmup, runs);
  } catch (e) {
    console.error(`Error benchmarking ${repo}: ${e}`);
  }
}

console.log("\nDone.");
