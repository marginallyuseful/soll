import { describe, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { FIXTURES, type Mutation, type MutationResult } from "../python-ground-truth";
import * as check from "../python-soll-check";

const ALL_TEST_FILES = [
  "pkg/tests/test_p.py",
  "tests/sub/test_c.py",
  "tests/test_a.py",
  "tests/test_b.py",
];

function mutation(extra: Partial<Mutation> = {}): Mutation {
  return {
    id: "m",
    file: "src/a.py",
    kind: "raise-at-import",
    find: "x",
    replace: "y",
    pattern: 1,
    ...extra,
  };
}

function failing(files: string[], extra: Partial<MutationResult> = {}): MutationResult {
  return { outcome: files.length > 0 ? "failed" : "no-failure", failing_test_files: files, ...extra };
}

function envelope(data: unknown): unknown {
  return { ok: true, data, errors: [] };
}

function project(rootdir: string, testFiles: string[], runAll = false) {
  return { rootdir, cwd: rootdir, runAll, testFiles };
}

describe("readSelection", () => {
  test("maps the test files of each entry to repository paths", () => {
    const selection = check.readSelection(
      envelope({
        runAll: false,
        projects: [project(".", ["tests/test_a.py"]), project("pkg", ["tests/test_p.py"])],
      }),
    );
    expect(selection.files).toEqual(["pkg/tests/test_p.py", "tests/test_a.py"]);
    expect(selection.runAllRoots).toEqual([]);
  });

  test("lists the root of each entry that runs all", () => {
    const selection = check.readSelection(
      envelope({ runAll: false, projects: [project("pkg", [], true)] }),
    );
    expect(selection.runAllRoots).toEqual(["pkg"]);
  });

  test("treats a top-level runAll as a run of the whole repository", () => {
    const selection = check.readSelection(envelope({ runAll: true, projects: [] }));
    expect(selection.runAllRoots).toEqual(["."]);
  });

  test("rejects an envelope that is not ok", () => {
    expect(() =>
      check.readSelection({ ok: false, errors: [{ message: "boom" }] }),
    ).toThrow("boom");
  });
});

describe("isSelected", () => {
  const selection = { files: ["tests/test_a.py"], runAllRoots: ["pkg"] };

  test("accepts a listed file", () => {
    expect(check.isSelected("tests/test_a.py", selection)).toBe(true);
  });

  test("accepts a file below a runAll root", () => {
    expect(check.isSelected("pkg/tests/test_p.py", selection)).toBe(true);
  });

  test("rejects a file outside the listed files and the runAll roots", () => {
    expect(check.isSelected("tests/test_b.py", selection)).toBe(false);
    expect(check.isSelected("pkgx/test_q.py", selection)).toBe(false);
  });

  test("accepts each file when the runAll root is the repository root", () => {
    expect(check.isSelected("tests/test_b.py", { files: [], runAllRoots: ["."] })).toBe(true);
  });
});

describe("judge", () => {
  test("passes when each failing file is selected", () => {
    const result = check.judge(
      mutation(),
      failing(["tests/test_a.py"]),
      { files: ["tests/test_a.py", "tests/test_b.py"], runAllRoots: [] },
      ALL_TEST_FILES,
    );
    expect(result.status).toBe("pass");
    expect(result.missed).toEqual([]);
    expect(result.selectedCount).toBe(2);
    expect(result.share).toBe(0.5);
  });

  test("misses and lists the failing files that no entry selects", () => {
    const result = check.judge(
      mutation(),
      failing(["tests/test_a.py", "tests/test_b.py"]),
      { files: ["tests/test_a.py"], runAllRoots: [] },
      ALL_TEST_FILES,
    );
    expect(result.status).toBe("miss");
    expect(result.missed).toEqual(["tests/test_b.py"]);
  });

  test("passes through runAll and counts the files below its root", () => {
    const result = check.judge(
      mutation(),
      failing(["tests/test_a.py"]),
      { files: [], runAllRoots: ["."] },
      ALL_TEST_FILES,
    );
    expect(result.status).toBe("pass");
    expect(result.selectedCount).toBe(4);
    expect(result.share).toBe(1);
  });

  test("reports a miss of a gap mutation as a gap", () => {
    const result = check.judge(
      mutation({ gap: "exec-import" }),
      failing(["tests/test_a.py"], { gap: "exec-import" }),
      { files: [], runAllRoots: [] },
      ALL_TEST_FILES,
    );
    expect(result.status).toBe("gap");
    expect(result.missed).toEqual(["tests/test_a.py"]);
  });

  test("passes a control mutation with any selection", () => {
    const result = check.judge(
      mutation({ expect: "no-failure" }),
      failing([], { expect: "no-failure" }),
      { files: ["tests/test_a.py"], runAllRoots: [] },
      ALL_TEST_FILES,
    );
    expect(result.status).toBe("control");
    expect(result.selectedCount).toBe(1);
  });
});

describe("median", () => {
  test("takes the middle value of an odd count", () => {
    expect(check.median([0.5, 0.1, 0.3])).toBe(0.3);
  });

  test("takes the mean of the two middle values of an even count", () => {
    expect(check.median([0.1, 0.2, 0.3, 0.4])).toBeCloseTo(0.25);
  });

  test("gives 0 for no values", () => {
    expect(check.median([])).toBe(0);
  });
});

describe("summarize", () => {
  const judgements: check.Judgement[] = [
    { id: "a", status: "pass", failing: ["t1"], selected: ["t1"], missed: [], selectedCount: 1, share: 0.25 },
    { id: "b", status: "miss", failing: ["t2"], selected: [], missed: ["t2"], selectedCount: 0, share: 0 },
    { id: "c", status: "gap", failing: ["t3"], selected: [], missed: ["t3"], selectedCount: 0, share: 0, gap: "exec-import" },
    { id: "d", status: "control", failing: [], selected: [], missed: [], selectedCount: 2, share: 0.5 },
  ];

  test("names the corpus, counts each status and gives the median share", () => {
    const lines = check.summarize("main", judgements, 4);
    expect(lines[0]).toBe("summary: corpus=main mutations=4 pass=1 miss=1 gap=1 control=1 error=0 median-share=0.125 test-files=4");
  });

  test("lists each miss, each gap and each control", () => {
    const text = check.summarize("main", judgements, 4).join("\n");
    expect(text).toContain("miss b: failing=t2 selected=(none)");
    expect(text).toContain("gap c (exec-import): missed=t3");
    expect(text).toContain("control d: selected 2/4");
  });

  test("fails the run on a miss or an error and not on a gap", () => {
    expect(check.hasFailure(judgements)).toBe(true);
    expect(check.hasFailure(judgements.filter((j) => j.status !== "miss"))).toBe(false);
  });
});

describe("prepareRepository", () => {
  test("commits the corpus and the mutation as two commits", () => {
    const source = mkdtempSync(join(tmpdir(), "soll-check-src-"));
    writeFileSync(join(source, "a.py"), "x = 1\n");
    const repo = join(mkdtempSync(join(tmpdir(), "soll-check-dst-")), "repo");
    check.prepareRepository(source, repo, mutation({ file: "a.py", find: "x = 1", replace: "x = 2" }));
    expect(readFileSync(join(repo, "a.py"), "utf8")).toBe("x = 2\n");
    const diff = Bun.spawnSync(["git", "diff", "--name-only", "HEAD~1", "HEAD"], { cwd: repo });
    expect(diff.stdout.toString().trim()).toBe("a.py");
  });
});

describe("mutationsOfCorpus", () => {
  const global = FIXTURES[2];

  test("gives each mutation of the corpus without a filter", () => {
    expect(check.mutationsOfCorpus(global, null).map((m) => m.id)).toContain("break-hook-xfail-all");
  });

  test("keeps the ids that the corpus has and skips the others", () => {
    const ids = ["break-setuppy-plug-fixture", "basic-math-ops-missing"];
    expect(check.mutationsOfCorpus(global, ids).map((m) => m.id)).toEqual(["break-setuppy-plug-fixture"]);
  });

  test("gives no mutation when the filter names no id of the corpus", () => {
    expect(check.mutationsOfCorpus(global, ["basic-math-ops-missing"])).toEqual([]);
  });
});
