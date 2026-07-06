import { describe, test, expect, beforeEach, afterEach } from "bun:test";
import { mkdtemp, rm, writeFile, mkdir } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { readFile } from "node:fs/promises";
import { generateReport, checkReport, runRepo } from "../cli.ts";
import type { ChangeRecord, MissTag } from "../types.ts";

describe("runRepo", () => {
  let tmpDir: string;

  beforeEach(async () => {
    tmpDir = await mkdtemp(join(tmpdir(), "shadow-runrepo-test-"));
  });

  afterEach(async () => {
    await rm(tmpDir, { recursive: true, force: true });
  });

  test("creates the output directory if it does not exist", async () => {
    // Regression: runRepo used to call writeFileSync into a missing --out dir,
    // crashing with ENOENT after all (expensive) replays had already run. It
    // must create the directory tree first. An empty changes list exercises the
    // write path without needing a git repo or soll.
    const changesPath = join(tmpDir, "changes.json");
    await writeFile(changesPath, JSON.stringify([]));
    const outDir = join(tmpDir, "nested", "results");

    await runRepo("trpc", tmpDir, changesPath, outDir);

    const written = await readFile(join(outDir, "trpc.json"), "utf8");
    expect(JSON.parse(written)).toEqual([]);
  });
});

describe("generateReport + checkReport", () => {
  let tmpDir: string;

  beforeEach(async () => {
    tmpDir = await mkdtemp(join(tmpdir(), "shadow-cli-test-"));
  });

  afterEach(async () => {
    await rm(tmpDir, { recursive: true, force: true });
  });

  test("report with tagged miss passes validation", async () => {
    const resultsDir = join(tmpDir, "results");
    await mkdir(resultsDir, { recursive: true });

    const nestRecords: ChangeRecord[] = [
      {
        repo: "nest",
        changeId: "abc123",
        source: "replay",
        selected: ["packages/common/test/utils.spec.ts"],
        flips: ["packages/common/test/utils.spec.ts", "packages/core/test/router.spec.ts"],
        totalTests: 100,
        sound: false,
        misses: ["packages/core/test/router.spec.ts"],
        prunedFraction: 0.5,
      },
    ];

    await writeFile(join(resultsDir, "nest.json"), JSON.stringify(nestRecords, null, 2));

    const tagsPath = join(tmpDir, "tags.json");
    const tags: Record<string, MissTag> = {
      "nest:abc123": "resolver-gap",
    };
    await writeFile(tagsPath, JSON.stringify(tags, null, 2));

    const reportJsonPath = join(tmpDir, "report.json");
    const reportMdPath = join(tmpDir, "report.md");

    generateReport(resultsDir, tagsPath, reportJsonPath, reportMdPath);

    const problems = checkReport(reportJsonPath);
    expect(problems).toHaveLength(0);
  });

  test("report with untagged miss fails validation", async () => {
    const resultsDir = join(tmpDir, "results");
    await mkdir(resultsDir, { recursive: true });

    const effectRecords: ChangeRecord[] = [
      {
        repo: "effect",
        changeId: "def456",
        source: "replay",
        selected: [],
        flips: ["packages/effect/test/Effect.test.ts"],
        totalTests: 50,
        sound: false,
        misses: ["packages/effect/test/Effect.test.ts"],
        prunedFraction: 0.8,
      },
    ];

    await writeFile(join(resultsDir, "effect.json"), JSON.stringify(effectRecords, null, 2));

    const reportJsonPath = join(tmpDir, "report.json");
    const reportMdPath = join(tmpDir, "report.md");

    generateReport(resultsDir, undefined, reportJsonPath, reportMdPath);

    const problems = checkReport(reportJsonPath);
    expect(problems.length).toBeGreaterThan(0);
    expect(problems.some((p) => p.toLowerCase().includes("untagged"))).toBe(true);
  });
});
