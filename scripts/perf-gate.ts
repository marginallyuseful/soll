#!/usr/bin/env bun
/**
 * Perf gate: `soll affected` on a pinned public TypeScript monorepo must not
 * get slower.
 *
 * Steps (same in CI and locally):
 *   1. Fetch the pinned fixture commit shallowly (or reuse `--fixture-dir`).
 *   2. Give each binary its own copy of the checkout so their on-disk caches
 *      cannot interfere.
 *   3. Run `diagnose --write` with each binary, then one warm-up
 *      `affected --changed <file>` run.
 *   4. Time `--runs` runs per binary, alternating main and PR, and take the
 *      median of each.
 *   5. Append a blank line to the changed file in both checkouts, run each
 *      binary once to warm it, repeat step 4, and restore the file.
 *   6. Fail when the PR median of either series exceeds main by more than
 *      10 % and 30 ms, or exceeds 500 ms times the runner factor. The
 *      uncommitted-edit series uses the runner factor of the committed series.
 *   7. Repeat steps 2 to 4 for a generated repository of 3,000 test files with
 *      70 string literals each, with one uncommitted edit of a source file and
 *      one staged new source file (the dirty run, which cannot reuse the cached
 *      graph and runs the reducers). The limits are 10 % and 60 ms
 *      over main, and the runner factor of step 6 comes from the pinned fixture.
 *
 * Usage:
 *   bun scripts/perf-gate.ts --main-bin <soll> --pr-bin <soll> [--work <dir>]
 *     [--fixture-dir <dir>] [--changed <file>] [--runs 7] [--reference-ms <n>]
 *     [--summary <file>] [--literals-packages <n>]
 *
 * Exit codes: 0 pass, 1 gate failed, 2 setup or measurement error.
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

import fixture from "./lib/perf-gate-fixture.json";
import {
  DEFAULT_THRESHOLDS,
  evaluate,
  median,
  renderSummary,
  type Thresholds,
} from "./lib/perf-gate";
import {
  LITERALS_CHANGED,
  LITERALS_RELATIVE_MS,
  LITERALS_SHAPE,
  LITERALS_STAGED,
  writeLiteralsFixture,
} from "./lib/perf-gate-literals";

interface Options {
  work: string;
  fixtureDir: string | null;
  mainBin: string;
  prBin: string;
  changed: string;
  runs: number;
  referenceMs: number;
  summary: string | null;
  literalsPackages: number;
}

class SetupError extends Error {}

function parseArgs(argv: string[]): Options {
  const opts: Options = {
    work: path.resolve(".perf-gate"),
    fixtureDir: null,
    mainBin: "",
    prBin: "",
    changed: fixture.changedFile,
    runs: 7,
    referenceMs: fixture.referenceMs,
    summary: process.env.GITHUB_STEP_SUMMARY ?? null,
    literalsPackages: LITERALS_SHAPE.packages,
  };
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const value = argv[++i];
    if (value === undefined) throw new SetupError(`missing value for ${flag}`);
    switch (flag) {
      case "--work":
        opts.work = path.resolve(value);
        break;
      case "--fixture-dir":
        opts.fixtureDir = path.resolve(value);
        break;
      case "--main-bin":
        opts.mainBin = path.resolve(value);
        break;
      case "--pr-bin":
        opts.prBin = path.resolve(value);
        break;
      case "--changed":
        opts.changed = value;
        break;
      case "--runs":
        opts.runs = Number(value);
        break;
      case "--reference-ms":
        opts.referenceMs = Number(value);
        break;
      case "--summary":
        opts.summary = path.resolve(value);
        break;
      case "--literals-packages":
        opts.literalsPackages = Number(value);
        break;
      default:
        throw new SetupError(`unknown flag ${flag}`);
    }
  }
  if (!opts.mainBin || !opts.prBin) throw new SetupError("--main-bin and --pr-bin are required");
  if (!Number.isInteger(opts.runs) || opts.runs < 1) throw new SetupError("--runs must be >= 1");
  if (!Number.isInteger(opts.literalsPackages) || opts.literalsPackages < 0) {
    throw new SetupError("--literals-packages must be >= 0");
  }
  return opts;
}

function run(cmd: string, args: string[], cwd?: string): string {
  const r = spawnSync(cmd, args, { cwd, encoding: "utf8", maxBuffer: 1 << 30 });
  if (r.status !== 0) {
    throw new SetupError(
      `${cmd} ${args.join(" ")} failed (${r.status}): ${(r.stderr ?? "").slice(-500)}`,
    );
  }
  return r.stdout;
}

/** Shallow-fetch the pinned commit into `dir` unless it is already checked out. */
function ensureFixture(dir: string): string {
  const url = `https://github.com/${fixture.repo}.git`;
  if (fs.existsSync(path.join(dir, ".git"))) {
    const head = spawnSync("git", ["rev-parse", "HEAD"], { cwd: dir, encoding: "utf8" });
    if (head.status === 0 && head.stdout.trim() === fixture.commit) return fixture.commit;
    fs.rmSync(dir, { recursive: true, force: true });
  }
  fs.mkdirSync(dir, { recursive: true });
  run("git", ["init", "-q"], dir);
  run("git", ["remote", "add", "origin", url], dir);
  run("git", ["fetch", "-q", "--depth", "1", "origin", fixture.commit], dir);
  run("git", ["checkout", "-q", "FETCH_HEAD"], dir);
  return fixture.commit;
}

function copyCheckout(from: string, to: string): void {
  fs.rmSync(to, { recursive: true, force: true });
  fs.mkdirSync(path.dirname(to), { recursive: true });
  run("cp", ["-a", from, to]);
}

interface Affected {
  data?: { files?: unknown[] };
  timing?: { overlayFallback?: string | null };
}

/** One `soll affected --changed <file>` run; returns wall time in ms and the output when asked. */
function timeAffected(bin: string, cwd: string, changed: string, capture: boolean) {
  const start = process.hrtime.bigint();
  const r = spawnSync(bin, ["affected", "--changed", changed], {
    cwd,
    encoding: "utf8",
    maxBuffer: 1 << 30,
    stdio: ["ignore", capture ? "pipe" : "ignore", "ignore"],
  });
  const elapsed = Number(process.hrtime.bigint() - start) / 1e6;
  if (r.status !== 0) throw new SetupError(`${bin} affected exited with ${r.status}`);
  return { ms: elapsed, stdout: r.stdout as string | null };
}

function dependentCount(stdout: string | null): number {
  try {
    const parsed = JSON.parse(stdout ?? "") as Affected;
    return parsed.data?.files?.length ?? 0;
  } catch {
    return 0;
  }
}

function overlayFallback(stdout: string | null): string | null {
  try {
    const parsed = JSON.parse(stdout ?? "") as Affected;
    return parsed.timing?.overlayFallback ?? null;
  } catch {
    return null;
  }
}

function prepare(label: string, bin: string, cwd: string, changed: string): void {
  run(bin, ["diagnose", "--write"], cwd);
  const warm = timeAffected(bin, cwd, changed, true);
  const files = dependentCount(warm.stdout);
  if (files < 2) {
    throw new SetupError(
      `${label}: affected output for ${changed} lists ${files} files; the gate needs a file with dependents`,
    );
  }
  console.error(`${label}: warm-up ${warm.ms.toFixed(1)} ms, ${files} affected files`);
}

function appendBlankLine(dir: string, file: string): void {
  fs.appendFileSync(path.join(dir, file), "\n");
}

function stageNewFile(dir: string, file: string): void {
  fs.writeFileSync(path.join(dir, file), "export const staged = 1;\n");
  run("git", ["add", file], dir);
}

function restoreFile(dir: string, file: string): void {
  run("git", ["checkout", "--", file], dir);
}

function measure(opts: Options, mainDir: string, prDir: string, changed: string) {
  const mainRuns: number[] = [];
  const prRuns: number[] = [];
  for (let i = 0; i < opts.runs; i++) {
    const order = i % 2 === 0 ? ["main", "pr"] : ["pr", "main"];
    for (const which of order) {
      if (which === "main") {
        mainRuns.push(timeAffected(opts.mainBin, mainDir, changed, false).ms);
      } else {
        prRuns.push(timeAffected(opts.prBin, prDir, changed, false).ms);
      }
    }
  }
  return { mainRuns, prRuns };
}

function measureUncommittedEdit(opts: Options, mainDir: string, prDir: string) {
  appendBlankLine(mainDir, opts.changed);
  appendBlankLine(prDir, opts.changed);
  try {
    timeAffected(opts.mainBin, mainDir, opts.changed, false);
    timeAffected(opts.prBin, prDir, opts.changed, false);
    return measure(opts, mainDir, prDir, opts.changed);
  } finally {
    restoreFile(mainDir, opts.changed);
    restoreFile(prDir, opts.changed);
  }
}

function runLiteralsCase(opts: Options, thresholds: Thresholds, factor: number) {
  const source = path.join(opts.work, "literals-fixture");
  writeLiteralsFixture(source, { ...LITERALS_SHAPE, packages: opts.literalsPackages });
  const commit = run("git", ["rev-parse", "--short", "HEAD"], source).trim();
  const mainDir = path.join(opts.work, "literals-main");
  const prDir = path.join(opts.work, "literals-pr");
  copyCheckout(source, mainDir);
  copyCheckout(source, prDir);

  prepare("literals main", opts.mainBin, mainDir, LITERALS_CHANGED);
  prepare("literals pr", opts.prBin, prDir, LITERALS_CHANGED);
  for (const [label, bin, dir] of [
    ["main", opts.mainBin, mainDir],
    ["pr", opts.prBin, prDir],
  ] as const) {
    appendBlankLine(dir, LITERALS_CHANGED);
    stageNewFile(dir, LITERALS_STAGED);
    if (overlayFallback(timeAffected(bin, dir, LITERALS_CHANGED, true).stdout) === null) {
      throw new SetupError(
        `literals ${label}: the dirty run reused the cached graph, so it does not run the reducers`,
      );
    }
  }

  const { mainRuns, prRuns } = measure(opts, mainDir, prDir, LITERALS_CHANGED);
  const result = evaluate(
    median(mainRuns),
    median(prRuns),
    { ...thresholds, relativeMs: LITERALS_RELATIVE_MS },
    factor,
  );
  const markdown = renderSummary(result, {
    mainRuns,
    prRuns,
    file: LITERALS_CHANGED,
    commit: commit.slice(0, 12),
    series: "dirty run, 3,000 test files with 70 literals each",
    factorNote: `- runner factor: ${factor.toFixed(2)} (from the pinned fixture above; the tree has one uncommitted edit of the changed file and one staged new file)`,
  });
  return { result, markdown };
}

function main(): number {
  const opts = parseArgs(process.argv.slice(2));
  fs.mkdirSync(opts.work, { recursive: true });
  const source = opts.fixtureDir ?? path.join(opts.work, "fixture");
  const commit = opts.fixtureDir
    ? run("git", ["rev-parse", "--short", "HEAD"], source).trim()
    : ensureFixture(source);

  const mainDir = path.join(opts.work, "main");
  const prDir = path.join(opts.work, "pr");
  copyCheckout(source, mainDir);
  copyCheckout(source, prDir);

  prepare("main", opts.mainBin, mainDir, opts.changed);
  prepare("pr", opts.prBin, prDir, opts.changed);

  const { mainRuns, prRuns } = measure(opts, mainDir, prDir, opts.changed);

  const thresholds: Thresholds = { ...DEFAULT_THRESHOLDS, referenceMs: opts.referenceMs };
  const result = evaluate(median(mainRuns), median(prRuns), thresholds);
  const markdown = renderSummary(result, {
    mainRuns,
    prRuns,
    file: opts.changed,
    commit: commit.slice(0, 12),
  });
  const dirty = measureUncommittedEdit(opts, mainDir, prDir);
  const dirtyResult = evaluate(
    median(dirty.mainRuns),
    median(dirty.prRuns),
    thresholds,
    result.factor,
  );
  const dirtyMarkdown = renderSummary(dirtyResult, {
    mainRuns: dirty.mainRuns,
    prRuns: dirty.prRuns,
    file: opts.changed,
    commit: commit.slice(0, 12),
    series: "uncommitted edit",
  });
  const outputs = [markdown, dirtyMarkdown];
  let pass = result.pass && dirtyResult.pass;

  if (opts.literalsPackages > 0) {
    const literals = runLiteralsCase(opts, thresholds, result.factor);
    outputs.push(literals.markdown);
    pass = pass && literals.result.pass;
  }

  const report = outputs.join("\n");
  console.log(report);
  if (opts.summary) fs.appendFileSync(opts.summary, report + "\n");
  return pass ? 0 : 1;
}

try {
  process.exit(main());
} catch (err) {
  if (err instanceof SetupError) {
    console.error(`perf-gate: ${err.message}`);
    process.exit(2);
  }
  throw err;
}
