/**
 * Tests for the perf-gate decision logic and its CLI wrapper.
 *
 * The pure functions in `scripts/lib/perf-gate.ts` decide pass/fail from two
 * medians. The CLI tests run `scripts/perf-gate.ts` against a throwaway git
 * repo and shell stubs that stand in for the `soll` binaries.
 */

import { describe, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import {
  DEFAULT_THRESHOLDS,
  evaluate,
  median,
  renderSummary,
  runnerFactor,
} from "../lib/perf-gate";
import { LITERALS_RELATIVE_MS, LITERALS_SHAPE, literalsFiles } from "../lib/perf-gate-literals";

const REPO_ROOT = path.resolve(import.meta.dir, "..", "..");
const SCRIPT = path.join(REPO_ROOT, "scripts/perf-gate.ts");

describe("median", () => {
  test("odd count picks the middle value", () => {
    expect(median([5, 1, 9, 3, 7])).toBe(5);
  });

  test("even count averages the middle pair", () => {
    expect(median([4, 1, 3, 2])).toBe(2.5);
  });

  test("does not reorder its input", () => {
    const xs = [3, 1, 2];
    median(xs);
    expect(xs).toEqual([3, 1, 2]);
  });

  test("rejects an empty list", () => {
    expect(() => median([])).toThrow();
  });
});

describe("runnerFactor", () => {
  test("is the ratio of the runner main median to the reference", () => {
    expect(runnerFactor(300, 100)).toBe(3);
  });

  test("never drops below 1", () => {
    expect(runnerFactor(50, 100)).toBe(1);
  });
});

describe("evaluate", () => {
  const t = { ...DEFAULT_THRESHOLDS, referenceMs: 100 };

  test("passes when the PR matches main", () => {
    const r = evaluate(100, 100, t);
    expect(r.pass).toBe(true);
    expect(r.relativeFail).toBe(false);
    expect(r.absoluteFail).toBe(false);
  });

  test("budget is 500 ms times the runner factor", () => {
    const r = evaluate(200, 200, t);
    expect(r.factor).toBe(2);
    expect(r.budgetMs).toBe(1000);
  });

  test("fails when over 10 % and over 30 ms slower than main", () => {
    const r = evaluate(100, 135, t);
    expect(r.relativeFail).toBe(true);
    expect(r.pass).toBe(false);
  });

  test("passes when over 10 % but within 30 ms", () => {
    const r = evaluate(100, 125, t);
    expect(r.relativeFail).toBe(false);
  });

  test("passes when over 30 ms but within 10 %", () => {
    const r = evaluate(1000, 1090, { ...t, referenceMs: 1000 });
    expect(r.relativeFail).toBe(false);
  });

  test("exactly 10 % and 30 ms over is not a failure", () => {
    const r = evaluate(300, 330, { ...t, referenceMs: 300 });
    expect(r.relativeFail).toBe(false);
  });

  test("fails on the absolute budget even when equal to main", () => {
    const r = evaluate(600, 600, { ...t, referenceMs: 100 });
    expect(r.budgetMs).toBe(3000);
    expect(r.absoluteFail).toBe(false);
    const slow = evaluate(600, 3100, { ...t, referenceMs: 100 });
    expect(slow.absoluteFail).toBe(true);
    expect(slow.pass).toBe(false);
  });

  test("fails on the absolute budget alone when main is already over it", () => {
    const r = evaluate(600, 600, { ...t, referenceMs: 1200 });
    expect(r.factor).toBe(1);
    expect(r.relativeFail).toBe(false);
    expect(r.absoluteFail).toBe(true);
    expect(r.pass).toBe(false);
  });

  test("a given factor replaces the factor measured from the main median", () => {
    const r = evaluate(600, 700, t, 2);
    expect(r.factor).toBe(2);
    expect(r.budgetMs).toBe(1000);
    expect(r.absoluteFail).toBe(false);
  });

  test("a PR over the budget of the given factor fails", () => {
    const r = evaluate(600, 1100, t, 2);
    expect(r.absoluteFail).toBe(true);
    expect(r.pass).toBe(false);
  });

  test("a PR that is 182 ms slower than main on a 158 ms run fails", () => {
    const r = evaluate(158, 340, { ...t, referenceMs: 158 });
    expect(r.relativeFail).toBe(true);
    expect(r.pass).toBe(false);
  });

  test("the dirty many-literals limit passes a PR 28 ms slower and fails a PR 129 ms slower", () => {
    const limits = { ...t, relativeMs: LITERALS_RELATIVE_MS };
    expect(evaluate(154, 182, limits).pass).toBe(true);
    expect(evaluate(154, 283, limits).relativeFail).toBe(true);
  });

  test("a faster PR never fails", () => {
    const r = evaluate(200, 120, t);
    expect(r.deltaMs).toBe(-80);
    expect(r.pass).toBe(true);
  });
});

describe("renderSummary", () => {
  test("prints a table with main, PR, delta and budget", () => {
    const r = evaluate(100, 140, { ...DEFAULT_THRESHOLDS, referenceMs: 100 });
    const md = renderSummary(r, {
      mainRuns: [100],
      prRuns: [140],
      file: "a.ts",
      commit: "abc",
    });
    expect(md).toContain("| main | PR | delta | budget | result |");
    expect(md).toContain("runner factor");
    expect(md).toContain("FAIL");
  });

  test("names the series in the heading", () => {
    const r = evaluate(100, 100, { ...DEFAULT_THRESHOLDS, referenceMs: 100 });
    const ctx = { mainRuns: [100], prRuns: [100], file: "a.ts", commit: "abc" };
    expect(renderSummary(r, ctx)).not.toContain("uncommitted edit");
    expect(renderSummary(r, { ...ctx, series: "uncommitted edit" })).toContain(
      "median wall time (uncommitted edit)",
    );
  });
});

function makeFixture(): { dir: string; bin: string } {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perf-gate-"));
  const repo = path.join(dir, "repo");
  fs.mkdirSync(repo);
  const git = (...args: string[]) =>
    spawnSync("git", args, { cwd: repo, encoding: "utf8", stdio: "pipe" });
  git("init", "-q");
  git("config", "user.email", "t@example.com");
  git("config", "user.name", "t");
  fs.writeFileSync(path.join(repo, "a.ts"), "export const a = 1;\n");
  git("add", ".");
  git("commit", "-q", "-m", "init");
  const bin = path.join(dir, "bin");
  fs.mkdirSync(bin);
  return { dir, bin };
}

function stubSoll(
  file: string,
  sleepSeconds: string,
  dirtySleepSeconds = sleepSeconds,
  overlayFallback = '"graph-key"',
): void {
  fs.writeFileSync(
    file,
    [
      "#!/bin/sh",
      'if [ "$1" = diagnose ]; then : > soll.toml; exit 0; fi',
      `if [ -n "$(git status --porcelain --untracked-files=no packages)" ]; then sleep ${dirtySleepSeconds}; else sleep ${sleepSeconds}; fi`,
      `echo '{"data":{"files":["a.ts","b.ts"]},"timing":{"overlayFallback":${overlayFallback}}}'`,
      "",
    ].join("\n"),
    { mode: 0o755 },
  );
}

function runGate(
  dir: string,
  mainSleep: string,
  prSleep: string,
  extra: string[] = [],
  prDirtySleep = prSleep,
) {
  const mainBin = path.join(dir, "bin", "soll-main");
  const prBin = path.join(dir, "bin", "soll-pr");
  stubSoll(mainBin, mainSleep);
  stubSoll(prBin, prSleep, prDirtySleep);
  const summary = path.join(dir, "summary.md");
  const r = spawnSync(
    "bun",
    [
      SCRIPT,
      "--work",
      path.join(dir, "work"),
      "--fixture-dir",
      path.join(dir, "repo"),
      "--main-bin",
      mainBin,
      "--pr-bin",
      prBin,
      "--changed",
      "a.ts",
      "--runs",
      "3",
      "--reference-ms",
      "100",
      "--summary",
      summary,
      "--literals-packages",
      "0",
      ...extra,
    ],
    { encoding: "utf8" },
  );
  return { ...r, summary: fs.existsSync(summary) ? fs.readFileSync(summary, "utf8") : "" };
}

function stubSollSlowWhenDirty(file: string, cleanSleep: string, dirtySleep: string): void {
  fs.writeFileSync(
    file,
    [
      "#!/bin/sh",
      'if [ "$1" = diagnose ]; then : > soll.toml; exit 0; fi',
      'if [ -n "$(git status --porcelain --untracked-files=no a.ts)" ]; then',
      `  sleep ${dirtySleep}`,
      "else",
      `  sleep ${cleanSleep}`,
      "fi",
      'echo \'{"data":{"files":["a.ts","b.ts"]}}\'',
      "",
    ].join("\n"),
    { mode: 0o755 },
  );
}

describe("perf-gate CLI", () => {
  test("fails when the PR is slower only after an uncommitted edit, and restores the file", () => {
    const { dir } = makeFixture();
    const mainBin = path.join(dir, "bin", "soll-main");
    const prBin = path.join(dir, "bin", "soll-pr");
    stubSoll(mainBin, "0.2");
    stubSollSlowWhenDirty(prBin, "0.2", "0.6");
    const summary = path.join(dir, "summary.md");
    const r = spawnSync(
      "bun",
      [
        SCRIPT,
        "--work",
        path.join(dir, "work"),
        "--fixture-dir",
        path.join(dir, "repo"),
        "--main-bin",
        mainBin,
        "--pr-bin",
        prBin,
        "--changed",
        "a.ts",
        "--runs",
        "3",
        "--reference-ms",
        "100",
        "--summary",
        summary,
        "--literals-packages",
        "0",
      ],
      { encoding: "utf8" },
    );
    expect(r.status).toBe(1);
    const text = fs.readFileSync(summary, "utf8");
    expect(text).toContain("median wall time\n");
    expect(text).toContain("(uncommitted edit)");
    const status = spawnSync("git", ["status", "--porcelain", "--untracked-files=no"], {
      cwd: path.join(dir, "work", "pr"),
      encoding: "utf8",
    });
    expect(status.stdout).toBe("");
  }, 60000);

  test("passes when both binaries take the same time", () => {
    const { dir } = makeFixture();
    const r = runGate(dir, "0.2", "0.2");
    expect(r.status).toBe(0);
    expect(r.summary).toContain("PASS");
  }, 30000);

  test("fails and prints the table when the PR is slower", () => {
    const { dir } = makeFixture();
    const r = runGate(dir, "0.2", "0.5");
    expect(r.status).toBe(1);
    expect(r.summary).toContain("FAIL");
    expect(r.stdout).toContain("| main | PR | delta | budget | result |");
  }, 30000);

  test("fails when the affected output has no dependents", () => {
    const { dir } = makeFixture();
    const prBin = path.join(dir, "bin", "soll-pr");
    const mainBin = path.join(dir, "bin", "soll-main");
    stubSoll(mainBin, "0.1");
    fs.writeFileSync(prBin, "#!/bin/sh\nexit 0\n", { mode: 0o755 });
    const r = spawnSync(
      "bun",
      [
        SCRIPT,
        "--work",
        path.join(dir, "work"),
        "--fixture-dir",
        path.join(dir, "repo"),
        "--main-bin",
        mainBin,
        "--pr-bin",
        prBin,
        "--changed",
        "a.ts",
        "--runs",
        "3",
        "--reference-ms",
        "100",
        "--literals-packages",
        "0",
      ],
      { encoding: "utf8" },
    );
    expect(r.status).toBe(2);
  }, 30000);

  test("fails when the PR is slower only on the dirty run of the many-literals repository", () => {
    const { dir } = makeFixture();
    const r = runGate(dir, "0.2", "0.2", ["--literals-packages", "2"], "0.6");
    expect(r.status).toBe(1);
    expect(r.summary).toContain("3,000 test files with 70 literals each");
    expect(r.summary).toContain("FAIL");
  }, 60000);

  test("fails when the dirty run of the many-literals repository reuses the cached graph", () => {
    const { dir } = makeFixture();
    const mainBin = path.join(dir, "bin", "soll-main");
    const prBin = path.join(dir, "bin", "soll-pr");
    stubSoll(mainBin, "0.1");
    stubSoll(prBin, "0.1", "0.1", "null");
    const r = spawnSync(
      "bun",
      [
        SCRIPT,
        "--work",
        path.join(dir, "work"),
        "--fixture-dir",
        path.join(dir, "repo"),
        "--main-bin",
        mainBin,
        "--pr-bin",
        prBin,
        "--changed",
        "a.ts",
        "--runs",
        "3",
        "--reference-ms",
        "100",
        "--literals-packages",
        "2",
      ],
      { encoding: "utf8" },
    );
    expect(r.status).toBe(2);
    expect(r.stderr).toContain("reused the cached graph");
  }, 60000);

  test("passes all three series when the PR matches main on the dirty run", () => {
    const { dir } = makeFixture();
    const r = runGate(dir, "0.2", "0.2", ["--literals-packages", "2"]);
    expect(r.status).toBe(0);
    expect(r.summary.match(/PASS/g)?.length).toBe(3);
  }, 60000);
});

describe("many-literals fixture", () => {
  test("has 3,000 test files with 70 string literals each", () => {
    let tests = 0;
    let sources = 0;
    for (const [file, content] of literalsFiles(LITERALS_SHAPE)) {
      if (file.includes("/test/")) {
        tests++;
        expect(content.match(/expect\(value\(/g)?.length).toBe(70);
      } else if (file.includes("/src/")) {
        sources++;
      }
    }
    expect(tests).toBe(3000);
    expect(sources).toBe(10000);
  });
});
