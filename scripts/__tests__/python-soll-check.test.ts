import { describe, expect, test } from "bun:test";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { FIXTURES, OVERSIZED_MODULE, type Mutation, type MutationResult } from "../python-ground-truth";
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

function project(rootdir: string, testFiles: string[], extra: { runAll?: boolean; deselect?: string[] } = {}) {
  const deselect = (extra.deselect ?? []).flatMap((file) => ["--deselect", `${file}::`]);
  return {
    rootdir,
    cwd: rootdir,
    runAll: extra.runAll ?? false,
    testFiles,
    args: ["-c", "pytest.ini", "--rootdir", ".", ...deselect],
  };
}

function printed(args: string[], testFiles = ["tests/test_a.py"]): check.Selection {
  return check.readSelection(envelope({ runAll: false, projects: [{ rootdir: ".", runAll: false, testFiles, args }] }));
}

function selection(projects: ReturnType<typeof project>[], runAll = false): check.Selection {
  return check.readSelection(envelope({ runAll, projects }));
}

const TREE_FILES = [
  "tests/test_a.py",
  "tests/test_b.py",
  "tests/test_bb.py",
  "tests/sub/test_c.py",
  "tests/sub/deep/test_d.py",
  "tests/subtle/test_e.py",
];

const ABSOLUTE = "<absolute path of tests/test_b.py>";

const DESELECT_TABLE: { deselect: string; notRun: string[] }[] = [
  { deselect: "tests/sub", notRun: ["tests/sub/deep/test_d.py", "tests/sub/test_c.py", "tests/subtle/test_e.py"] },
  { deselect: "tests/sub/", notRun: ["tests/sub/deep/test_d.py", "tests/sub/test_c.py"] },
  { deselect: "tests/sub::", notRun: [] },
  { deselect: "tests/test_b", notRun: ["tests/test_b.py", "tests/test_bb.py"] },
  { deselect: "tests/test_b.py", notRun: ["tests/test_b.py"] },
  { deselect: "tests/test_b.py::", notRun: ["tests/test_b.py"] },
  { deselect: "./tests/test_b.py", notRun: [] },
  { deselect: ABSOLUTE, notRun: [] },
  { deselect: "tests/test_b.py::test_x", notRun: [] },
];

function notRun(deselect: string): string[] {
  const read = printed(["--deselect", deselect]);
  return TREE_FILES.filter((file) => !check.isRun(file, read)).sort();
}

function pytestDeselects(tree: string, deselect: string): string[] {
  const run = Bun.spawnSync(
    ["uv", "run", "--no-config", "--python", "3.12.3", "--with", "pytest==8.4.2", "pytest", "--collect-only", "-q", "-p", "no:cacheprovider", "--rootdir", ".", "--deselect", deselect, "tests"],
    { cwd: tree },
  );
  const collected = run.stdout.toString().split("\n").filter((line) => line.includes("::")).map((line) => line.split("::")[0]);
  return TREE_FILES.filter((file) => !collected.includes(file)).sort();
}

describe("readSelection", () => {
  test("reads the root, the run mode, the test files and the deselected prefixes of each entry", () => {
    const read = selection([
      project(".", ["tests/test_a.py"], { deselect: ["tests/test_b.py"] }),
      project("pkg", [], { runAll: true }),
    ]);
    expect(read.runAll).toBe(false);
    expect(read.entries).toEqual([
      { rootdir: ".", runAll: false, testFiles: ["tests/test_a.py"], deselected: ["tests/test_b.py::"] },
      { rootdir: "pkg", runAll: true, testFiles: [], deselected: [] },
    ]);
  });

  test("reads a top-level runAll", () => {
    expect(check.readSelection(envelope({ runAll: true, projects: [] })).runAll).toBe(true);
  });

  test("reads an entry without args as an entry that deselects nothing", () => {
    const read = check.readSelection(
      envelope({ runAll: false, projects: [{ rootdir: ".", runAll: false, testFiles: ["tests/test_a.py"] }] }),
    );
    expect(read.entries[0].deselected).toEqual([]);
  });

  test("rejects an envelope that is not ok", () => {
    expect(() =>
      check.readSelection({ ok: false, errors: [{ message: "boom" }] }),
    ).toThrow("boom");
  });
});

describe("isRun: the command that CI runs", () => {
  test("runs a file that the entry lists", () => {
    expect(check.isRun("tests/test_a.py", selection([project(".", ["tests/test_a.py"])]))).toBe(true);
  });

  test("runs a collected file that no deselect names", () => {
    const read = selection([project("typed_proj", ["tests/test_service.py"])]);
    expect(check.isRun("typed_proj/app/service.py", read)).toBe(true);
    expect(check.isRun("typed_proj/app/__init__.py", read)).toBe(true);
  });

  test("skips a file that the args of its entry deselect", () => {
    const read = selection([
      project("typed_proj", ["tests/test_service.py"], { deselect: ["app/service.py", "app/__init__.py"] }),
    ]);
    expect(check.isRun("typed_proj/app/service.py", read)).toBe(false);
    expect(check.isRun("typed_proj/app/__init__.py", read)).toBe(false);
    expect(check.isRun("typed_proj/tests/test_service.py", read)).toBe(true);
  });

  test("reads a deselect relative to the root of its entry", () => {
    const read = selection([project("pkg", ["tests/test_p.py"], { deselect: ["tests/test_q.py"] })]);
    expect(check.isRun("pkg/tests/test_q.py", read)).toBe(false);
    expect(check.isRun("tests/test_q.py", selection([project(".", ["tests/test_a.py"])]))).toBe(true);
  });

  test("skips a file when soll gives no entry whose root holds it", () => {
    const read = selection([project("pkg", ["tests/test_p.py"])]);
    expect(check.isRun("tests/test_a.py", read)).toBe(false);
    expect(check.isRun("pkgx/tests/test_q.py", read)).toBe(false);
  });

  test("skips a file when CI starts no run for its entry", () => {
    const read = selection([project("typed_proj", []), project(".", ["tests/test_a.py"])]);
    expect(check.isRun("typed_proj/tests/test_service.py", read)).toBe(false);
    expect(check.isRun("typed_proj/app/service.py", read)).toBe(false);
  });

  test("judges a file by the entry with the nearest root", () => {
    const read = selection([project(".", ["tests/test_a.py"]), project("pkg", [], { deselect: ["tests/test_p.py"] })]);
    expect(check.isRun("pkg/tests/test_p.py", read)).toBe(false);
    expect(check.isRun("tests/test_a.py", read)).toBe(true);
  });

  test("skips a file when its node id prefix starts with the deselect string", () => {
    expect(check.isRun("tests/test_b.py", printed(["--deselect", "tests/test_b.py::"]))).toBe(false);
    expect(check.isRun("tests/test_b.py", printed(["--deselect", "tests/test_b.py"]))).toBe(false);
    expect(check.isRun("tests/test_a.py", printed(["--deselect", "tests/test_b.py"]))).toBe(true);
  });

  for (const row of DESELECT_TABLE) {
    test(`follows pytest for the deselect string ${row.deselect}`, () => {
      expect(notRun(row.deselect)).toEqual(row.notRun);
    });
  }

  test("follows pytest for each deselect string of the table", () => {
    const tree = mkdtempSync(join(tmpdir(), "soll-check-pytest-"));
    for (const file of TREE_FILES) {
      mkdirSync(dirname(join(tree, file)), { recursive: true });
      writeFileSync(join(tree, file), "def test_x():\n    pass\n\n\ndef test_y():\n    pass\n");
    }
    for (const row of DESELECT_TABLE) {
      const deselect = row.deselect === ABSOLUTE ? join(tree, "tests/test_b.py") : row.deselect;
      expect({ deselect: row.deselect, notRun: notRun(deselect) }).toEqual({
        deselect: row.deselect,
        notRun: pytestDeselects(tree, deselect),
      });
    }
  }, 120_000);

  test("runs each file of an entry that runs all", () => {
    const read = selection([project("pkg", [], { runAll: true })]);
    expect(check.isRun("pkg/tests/test_p.py", read)).toBe(true);
    expect(check.isRun("pkg/app/service.py", read)).toBe(true);
    expect(check.isRun("tests/test_a.py", read)).toBe(false);
  });

  test("runs each file when the top-level runAll is set", () => {
    expect(check.isRun("tests/test_a.py", check.readSelection(envelope({ runAll: true, projects: [] })))).toBe(true);
  });
});

describe("judge", () => {
  test("passes when CI runs each failing file", () => {
    const result = check.judge(
      mutation(),
      failing(["tests/test_a.py"]),
      selection([project(".", ["tests/test_a.py", "tests/test_b.py"], { deselect: ["pkg/tests/test_p.py", "tests/sub/test_c.py"] })]),
      ALL_TEST_FILES,
    );
    expect(result.status).toBe("pass");
    expect(result.missed).toEqual([]);
    expect(result.selectedCount).toBe(2);
    expect(result.share).toBe(0.5);
    expect(result.selected).toEqual(["tests/test_a.py", "tests/test_b.py"]);
  });

  test("counts a test file that soll does not list and does not deselect as run", () => {
    const result = check.judge(mutation(), failing(["tests/test_a.py"]), selection([project(".", ["tests/test_b.py"])]), ALL_TEST_FILES);
    expect(result.status).toBe("pass");
    expect(result.selectedCount).toBe(4);
  });

  test("misses a failing file that the args deselect", () => {
    const result = check.judge(
      mutation(),
      failing(["tests/test_a.py", "tests/test_b.py"]),
      selection([project(".", ["tests/test_a.py"], { deselect: ["tests/test_b.py"] })]),
      ALL_TEST_FILES,
    );
    expect(result.status).toBe("miss");
    expect(result.missed).toEqual(["tests/test_b.py"]);
  });

  test("misses a failing file when soll prints no entry for it", () => {
    const result = check.judge(mutation(), failing(["tests/test_a.py"]), selection([]), ALL_TEST_FILES);
    expect(result.status).toBe("miss");
    expect(result.missed).toEqual(["tests/test_a.py"]);
    expect(result.selectedCount).toBe(0);
  });

  test("misses a failing file when its entry has no test file and no runAll", () => {
    const result = check.judge(mutation(), failing(["tests/test_a.py"]), selection([project(".", [])]), ALL_TEST_FILES);
    expect(result.status).toBe("miss");
  });

  test("passes through runAll and counts the files below its root", () => {
    const result = check.judge(mutation(), failing(["tests/test_a.py"]), selection([project(".", [], { runAll: true })]), ALL_TEST_FILES);
    expect(result.status).toBe("pass");
    expect(result.selectedCount).toBe(4);
    expect(result.share).toBe(1);
    expect(result.selected).toEqual(["runAll:."]);
  });

  test("reports a miss of a gap mutation as a gap", () => {
    const result = check.judge(
      mutation({ gap: "exec-import" }),
      failing(["tests/test_a.py"], { gap: "exec-import" }),
      selection([]),
      ALL_TEST_FILES,
    );
    expect(result.status).toBe("gap");
    expect(result.missed).toEqual(["tests/test_a.py"]);
  });

  test("passes a control mutation with any selection", () => {
    const result = check.judge(
      mutation({ expect: "no-failure" }),
      failing([], { expect: "no-failure" }),
      selection([project(".", ["tests/test_a.py"], { deselect: ["pkg/tests/test_p.py", "tests/sub/test_c.py", "tests/test_b.py"] })]),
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
    const error: check.Judgement = { id: "e", status: "error", failing: [], selected: [], missed: [], selectedCount: 0, share: 0, error: "boom" };
    const withoutMiss = judgements.filter((j) => j.status !== "miss");
    expect(check.hasFailure(judgements)).toBe(true);
    expect(check.hasFailure(withoutMiss)).toBe(false);
    expect(check.hasFailure([...withoutMiss, error])).toBe(true);
  });

  test("reports a gap that soll now catches as a stale marker and does not fail the run", () => {
    const caught: check.Judgement = { id: "g", status: "gap", failing: ["t4"], selected: ["t4"], missed: [], selectedCount: 1, share: 0.25, gap: "test-order" };
    const lines = check.summarize("main", [caught, judgements[2]], 4);
    expect(lines.filter((line) => line.startsWith("stale "))).toEqual([
      "stale g (test-order): soll selects each failing file, so the marker is out of date",
    ]);
    expect(lines[0]).toContain("gap=2");
    expect(check.hasFailure([caught])).toBe(false);
  });
});

describe("prepareRepository", () => {
  const [main, config] = FIXTURES;

  function sourceWith(files: Record<string, string>): string {
    const source = mkdtempSync(join(tmpdir(), "soll-check-src-"));
    for (const [rel, text] of Object.entries(files)) {
      mkdirSync(dirname(join(source, rel)), { recursive: true });
      writeFileSync(join(source, rel), text);
    }
    return source;
  }

  function destination(): string {
    return join(mkdtempSync(join(tmpdir(), "soll-check-dst-")), "repo");
  }

  function sizeAt(repo: string, revision: string, file: string): number {
    const run = Bun.spawnSync(["git", "cat-file", "-s", `${revision}:${file}`], { cwd: repo });
    return Number(run.stdout.toString());
  }

  test("commits the corpus and the mutation as two commits", () => {
    const source = sourceWith({ "a.py": "x = 1\n", [OVERSIZED_MODULE]: "" });
    const repo = destination();
    check.prepareRepository(source, repo, mutation({ file: "a.py", find: "x = 1", replace: "x = 2" }), main);
    expect(readFileSync(join(repo, "a.py"), "utf8")).toBe("x = 2\n");
    const diff = Bun.spawnSync(["git", "diff", "--name-only", "HEAD~1", "HEAD"], { cwd: repo });
    expect(diff.stdout.toString().trim()).toBe("a.py");
  });

  test("grows the oversized module of the main corpus in both commits", () => {
    const source = sourceWith({ "a.py": "x = 1\n", [OVERSIZED_MODULE]: "BIG = 1\n" });
    const repo = destination();
    check.prepareRepository(source, repo, mutation({ file: "a.py", find: "x = 1", replace: "x = 2" }), main);
    const twoMiB = 2 * 1024 * 1024;
    expect(statSync(join(repo, OVERSIZED_MODULE)).size).toBeGreaterThan(twoMiB);
    expect(sizeAt(repo, "HEAD~1", OVERSIZED_MODULE)).toBeGreaterThan(twoMiB);
    expect(sizeAt(repo, "HEAD", OVERSIZED_MODULE)).toBeGreaterThan(twoMiB);
  });

  test("grows the oversized module before it applies a mutation of that module", () => {
    const source = sourceWith({ [OVERSIZED_MODULE]: "BIG = 1\n" });
    const repo = destination();
    check.prepareRepository(source, repo, mutation({ file: OVERSIZED_MODULE, find: "BIG = 1", replace: "BIG = 2" }), main);
    expect(readFileSync(join(repo, OVERSIZED_MODULE), "utf8").startsWith("BIG = 2\n")).toBe(true);
    expect(sizeAt(repo, "HEAD", OVERSIZED_MODULE)).toBeGreaterThan(2 * 1024 * 1024);
  });

  test("leaves a corpus with runs unchanged", () => {
    const source = sourceWith({ "a.py": "x = 1\n" });
    const repo = destination();
    check.prepareRepository(source, repo, mutation({ file: "a.py", find: "x = 1", replace: "x = 2" }), config);
    expect(statSync(join(repo, "a.py")).size).toBe(6);
  });

  test("ignores a host GIT_INDEX_FILE", () => {
    const hostRepo = mkdtempSync(join(tmpdir(), "soll-check-host-"));
    writeFileSync(join(hostRepo, "host.py"), "h = 1\n");
    Bun.spawnSync(["git", "init", "-q"], { cwd: hostRepo });
    Bun.spawnSync(["git", "add", "host.py"], { cwd: hostRepo });
    const hostIndex = join(hostRepo, "host.index");
    copyFileSync(join(hostRepo, ".git", "index"), hostIndex);
    const before = readFileSync(hostIndex);
    const saved = process.env.GIT_INDEX_FILE;
    process.env.GIT_INDEX_FILE = hostIndex;
    try {
      const source = sourceWith({ "a.py": "x = 1\n", [OVERSIZED_MODULE]: "" });
      const repo = destination();
      check.prepareRepository(source, repo, mutation({ file: "a.py", find: "x = 1", replace: "x = 2" }), main);
      const listing = Bun.spawnSync(["git", "ls-files"], { cwd: repo, env: { ...process.env, GIT_INDEX_FILE: undefined } });
      expect(listing.stdout.toString()).toContain("a.py");
      expect(readFileSync(hostIndex).equals(before)).toBe(true);
    } finally {
      if (saved === undefined) delete process.env.GIT_INDEX_FILE;
      else process.env.GIT_INDEX_FILE = saved;
    }
  });

  test("ignores the git configuration of the host", () => {
    const host = mkdtempSync(join(tmpdir(), "soll-check-config-"));
    const excludes = join(host, "excludes");
    const hooks = join(host, "hooks");
    writeFileSync(excludes, "lib/\n");
    mkdirSync(hooks);
    writeFileSync(join(hooks, "pre-commit"), "#!/bin/sh\nexit 1\n", { mode: 0o755 });
    const saved = { ...process.env };
    Object.assign(process.env, {
      GIT_CONFIG_COUNT: "2",
      GIT_CONFIG_KEY_0: "core.excludesFile",
      GIT_CONFIG_VALUE_0: excludes,
      GIT_CONFIG_KEY_1: "core.hooksPath",
      GIT_CONFIG_VALUE_1: hooks,
    });
    try {
      const source = sourceWith({ "lib/a.py": "x = 1\n", [OVERSIZED_MODULE]: "" });
      const repo = destination();
      check.prepareRepository(source, repo, mutation({ file: "lib/a.py", find: "x = 1", replace: "x = 2" }), main);
      const tracked = Bun.spawnSync(["git", "ls-tree", "-r", "--name-only", "HEAD~1"], { cwd: repo });
      expect(tracked.stdout.toString()).toContain("lib/a.py");
    } finally {
      for (const key of Object.keys(process.env)) if (!(key in saved)) delete process.env[key];
      Object.assign(process.env, saved);
    }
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
