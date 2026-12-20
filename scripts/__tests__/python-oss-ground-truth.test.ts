import { afterAll, beforeAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

import * as driver from "../python-oss-ground-truth";

setDefaultTimeout(60_000);

type Files = Record<string, string | Uint8Array>;

const CFG = {
  url: "",
  pkgDir: "pkg",
  pythonPath: ".",
  testDirs: ["tests"],
  extras: [],
  serialOnly: false,
} as driver.RepoConfig;
const BOM = [0xef, 0xbb, 0xbf];

const scratchRoots: string[] = [];

function scratch(name: string): string {
  const dir = mkdtempSync(join(tmpdir(), "soll-pyoss-test-" + name + "-"));
  scratchRoots.push(dir);
  return dir;
}

function writeFiles(root: string, files: Files): void {
  for (const [rel, content] of Object.entries(files)) {
    const full = join(root, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content);
  }
}

function run(cmd: string[], cwd?: string): string {
  return execFileSync(cmd[0], cmd.slice(1), {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
}

function stderrOfPythonModule(path: string): string {
  const p = Bun.spawnSync([
    "python3",
    "-I",
    "-c",
    "import sys; exec(compile(open(sys.argv[1], 'rb').read(), sys.argv[1], 'exec'))",
    path,
  ]);
  return p.stderr.toString();
}

function isZombie(pid: number): boolean {
  try {
    const stat = readFileSync("/proc/" + pid + "/stat", "utf8");
    return stat.slice(stat.lastIndexOf(")") + 2, stat.lastIndexOf(")") + 3) === "Z";
  } catch {
    return false;
  }
}

function isAlive(pid: number): boolean {
  if (isZombie(pid)) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function withEnv<T>(vars: Record<string, string>, body: () => Promise<T>): Promise<T> {
  const saved = Object.fromEntries(Object.keys(vars).map((k) => [k, process.env[k]]));
  Object.assign(process.env, vars);
  return body().finally(() => {
    for (const [k, v] of Object.entries(saved)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  });
}

function rawResult(over: Partial<driver.RawResult>): driver.RawResult {
  return {
    id: "raise-at-import:pkg/a.py",
    file: "pkg/a.py",
    kind: "raise-at-import",
    status: "ran",
    badIds: [],
    unseenFiles: [],
    ...over,
  };
}

function stored(over: Partial<driver.MutationResult>): driver.MutationResult {
  return {
    id: "raise-at-import:pkg/a.py",
    file: "pkg/a.py",
    kind: "raise-at-import",
    outcome: "failed",
    failing_test_files: ["tests/a.py"],
    ...over,
  };
}

afterAll(() => {
  for (const d of scratchRoots) rmSync(d, { recursive: true, force: true });
});

describe("isAlive", () => {
  test("a running process is alive and a missing process is not", () => {
    const child = Bun.spawn(["sleep", "30"]);
    try {
      expect(isAlive(child.pid)).toBe(true);
    } finally {
      child.kill("SIGKILL");
    }
    expect(isAlive(2 ** 22 + 12345)).toBe(false);
  });

  test("a zombie process that nobody reaped is not alive", async () => {
    const parent = Bun.spawn(
      [
        "python3",
        "-c",
        "import subprocess, time; p = subprocess.Popen(['true']); print(p.pid, flush=True); time.sleep(60)",
      ],
      { stdout: "pipe" },
    );
    try {
      const reader = parent.stdout.getReader();
      const first = await reader.read();
      const zombiePid = Number(new TextDecoder().decode(first.value).trim());
      await Bun.sleep(500);
      expect(readFileSync("/proc/" + zombiePid + "/stat", "utf8")).toContain(") Z ");
      expect(isAlive(zombiePid)).toBe(false);
    } finally {
      parent.kill("SIGKILL");
    }
  });
});

describe("parseArgs", () => {
  test("flask defaults to 2 jobs and accepts more", () => {
    expect(driver.parseArgs(["--repo", "flask", "--write"]).jobs).toBe(2);
    expect(driver.parseArgs(["--repo", "flask", "--write", "--jobs", "3"]).jobs).toBe(3);
  });

  test("httpx defaults to 1 job because its tests use a fixed port", () => {
    expect(driver.parseArgs(["--repo", "httpx", "--write"]).jobs).toBe(1);
  });

  test("httpx rejects more than 1 job", () => {
    expect(() => driver.parseArgs(["--repo", "httpx", "--write", "--jobs", "2"])).toThrow(
      /--jobs 1/,
    );
  });
});

describe("analyze and applyMutation", () => {
  test("a file with a byte order mark gets a mutation that raises at import", () => {
    const root = scratch("bom");
    writeFiles(root, {
      "pkg/mod.py": new Uint8Array([
        ...BOM,
        ...Buffer.from("import os\n\n\ndef f():\n    return 1\n"),
      ]),
    });
    const analysis = driver.analyze(join(root, "pkg/mod.py"));
    expect(analysis.insertAfter).toBe(0);
    driver.applyMutation(
      root,
      { id: "x", file: "pkg/mod.py", kind: "raise-at-import" },
      analysis.insertAfter,
    );
    expect(stderrOfPythonModule(join(root, "pkg/mod.py"))).toContain("RuntimeError: soll-mutation");
  });

  test("a file with a latin-1 coding cookie keeps the cookie first", () => {
    const root = scratch("latin1");
    const source = Buffer.from(
      '# -*- coding: latin-1 -*-\nname = "\xe9"\n\n\ndef f():\n    return name\n',
      "latin1",
    );
    writeFiles(root, { "pkg/mod.py": source });
    const analysis = driver.analyze(join(root, "pkg/mod.py"));
    expect(analysis.insertAfter).toBe(1);
    driver.applyMutation(
      root,
      { id: "x", file: "pkg/mod.py", kind: "raise-at-import" },
      analysis.insertAfter,
    );
    expect(stderrOfPythonModule(join(root, "pkg/mod.py"))).toContain("RuntimeError: soll-mutation");
  });

  test("a function in a latin-1 file can be broken", () => {
    const root = scratch("latin1-fn");
    const source = Buffer.from(
      '# -*- coding: latin-1 -*-\nname = "\xe9"\n\n\ndef f():\n    return name\n',
      "latin1",
    );
    writeFiles(root, { "pkg/mod.py": source });
    const fn = driver.analyze(join(root, "pkg/mod.py")).functions[0];
    driver.applyMutation(
      root,
      {
        id: "x",
        file: "pkg/mod.py",
        kind: "break-function",
        line: fn.line,
        endLine: fn.endLine,
        indent: fn.indent,
      },
      0,
    );
    expect(stderrOfPythonModule(join(root, "pkg/mod.py"))).toBe("");
    expect(
      readFileSync(join(root, "pkg/mod.py")).includes('raise RuntimeError("soll-mutation")'),
    ).toBe(true);
  });

  test("a form feed does not shift the line numbers", () => {
    const root = scratch("formfeed");
    writeFiles(root, { "pkg/mod.py": "x = 1\n\x0c\ndef f():\n    return 1\n" });
    expect(driver.analyze(join(root, "pkg/mod.py")).functions.map((f) => f.name)).toEqual(["f"]);
  });
});

describe("listMutations", () => {
  test("every support file under the test directory gets one raise-at-import mutation", () => {
    const root = scratch("list");
    writeFiles(root, {
      "pkg/__init__.py": "",
      "pkg/mod.py": "def f():\n    return 1\n",
      "tests/__init__.py": "",
      "tests/conftest.py": "",
      "tests/test_x.py": "def test_x():\n    pass\n",
      "tests/x_test.py": "def test_y():\n    pass\n",
      "tests/helpers.py": "",
      "tests/test_apps/app.py": "",
      "tests/test_apps/inner/flask.py": "",
      "tests/data.txt": "",
    });
    const ids = driver.listMutations(root, CFG).map((m) => m.id);
    const supportFiles = [
      "tests/__init__.py",
      "tests/conftest.py",
      "tests/helpers.py",
      "tests/test_apps/app.py",
      "tests/test_apps/inner/flask.py",
    ];
    for (const f of supportFiles)
      expect(ids.filter((id) => id === "raise-at-import:" + f)).toHaveLength(1);
    expect(ids.some((id) => id.includes("tests/test_x.py") || id.includes("tests/x_test.py"))).toBe(
      false,
    );
  });
});

describe("finalize", () => {
  const testFiles = ["tests/a.py", "tests/b.py", "tests/sub/c.py"];

  test("a new failure in a file that failed in the baseline stays in the result", () => {
    const r = driver.finalize(
      rawResult({ badIds: ["tests/a.py::t2"] }),
      new Set(["tests/a.py::t1"]),
      testFiles,
    );
    expect(r.outcome).toBe("failed");
    expect(r.failing_test_files).toEqual(["tests/a.py"]);
  });

  test("a failure that the baseline already has is removed", () => {
    const r = driver.finalize(
      rawResult({ badIds: ["tests/a.py::t1"] }),
      new Set(["tests/a.py::t1"]),
      testFiles,
    );
    expect(r.outcome).toBe("no-failure");
    expect(r.failing_test_files).toEqual([]);
  });

  test("a directory collection error maps to the test files below it", () => {
    const r = driver.finalize(rawResult({ badIds: ["tests/sub"] }), new Set(), testFiles);
    expect(r.failing_test_files).toEqual(["tests/sub/c.py"]);
  });

  test("files without a case count as failing", () => {
    const r = driver.finalize(rawResult({ unseenFiles: ["tests/b.py"] }), new Set(), testFiles);
    expect(r.failing_test_files).toEqual(["tests/b.py"]);
    expect(r.outcome).toBe("failed");
  });

  test.each(["startup-failure", "timeout", "error"] as const)(
    "status %s keeps its outcome and lists all test files",
    (status) => {
      const r = driver.finalize(
        rawResult({
          status,
          unseenFiles: testFiles,
          error: status === "error" ? "boom" : undefined,
        }),
        new Set(["tests/a.py::t1"]),
        testFiles,
      );
      expect(r.outcome).toBe(status);
      expect(r.failing_test_files).toEqual(testFiles);
      expect(r.error).toBe(status === "error" ? "boom" : undefined);
    },
  );
});

describe("analyzeBaseline", () => {
  const report = (cases: [string, boolean][]): driver.Report => ({
    cases: cases.map(([id, bad]) => ({ id, bad })),
    tests: cases.length,
    failures: 0,
    errors: 0,
    skipped: 0,
  });

  test("a test that fails in both runs is a baseline failure and a test that differs is flaky", () => {
    const a = report([
      ["tests/a.py::t1", true],
      ["tests/a.py::t2", true],
      ["tests/b.py::t3", false],
    ]);
    const b = report([
      ["tests/a.py::t1", true],
      ["tests/a.py::t2", false],
      ["tests/b.py::t3", false],
    ]);
    const base = driver.analyzeBaseline([a, b]);
    expect(base.failing).toEqual(["tests/a.py::t1"]);
    expect(base.flaky).toEqual(["tests/a.py::t2"]);
    expect(base.testFiles).toEqual(["tests/a.py", "tests/b.py"]);
  });

  test("a failed directory collector is not a test file", () => {
    const base = driver.analyzeBaseline([
      report([
        ["tests/sub", true],
        ["tests/a.py::t1", false],
      ]),
    ]);
    expect(base.testFiles).toEqual(["tests/a.py"]);
  });
});

describe("runAll", () => {
  const mutations: driver.Mutation[] = [0, 1, 2, 3, 4].map((i) => ({
    id: "raise-at-import:pkg/m" + i + ".py",
    file: "pkg/m" + i + ".py",
    kind: "raise-at-import",
  }));
  const testFiles = ["tests/a.py"];

  test("an exception in one mutation gives an error result and keeps the others", async () => {
    const results = await driver.runAll({
      mutations,
      jobs: 2,
      deadline: Date.now() + 60_000,
      testFiles,
      excluded: new Set(),
      runOne: async (m, i) => {
        if (i === 2) throw new Error("analyze failed");
        return rawResult({ id: m.id, file: m.file });
      },
    });
    expect(results.map((r) => r?.outcome)).toEqual([
      "no-failure",
      "no-failure",
      "error",
      "no-failure",
      "no-failure",
    ]);
    expect(results[2]?.failing_test_files).toEqual(testFiles);
    expect(results[2]?.error).toContain("analyze failed");
  });

  test("a mutation after the deadline is skipped", async () => {
    const results = await driver.runAll({
      mutations,
      jobs: 1,
      deadline: Date.now() - 1,
      testFiles,
      excluded: new Set(),
      runOne: async (m) => rawResult({ id: m.id }),
    });
    expect(results).toEqual([null, null, null, null, null]);
  });
});

describe("rerunCompare", () => {
  const same = stored({});
  const other = stored({ failing_test_files: ["tests/a.py", "tests/b.py"] });
  const sequence = (...results: driver.MutationResult[]) => {
    let calls = 0;
    return { run: async () => results[Math.min(calls++, results.length - 1)], calls: () => calls };
  };

  test("a matching first run is SAME after one run", async () => {
    const s = sequence(same);
    expect((await driver.rerunCompare(same, s.run)).status).toBe("SAME");
    expect(s.calls()).toBe(1);
  });

  test("a different first run and a matching second run is FLAKY", async () => {
    const s = sequence(other, same);
    expect((await driver.rerunCompare(same, s.run)).status).toBe("FLAKY");
  });

  test("two equal runs that differ from the stored result are DIFF with the differing files", async () => {
    const s = sequence(other, other);
    const c = await driver.rerunCompare(same, s.run);
    expect(c.status).toBe("DIFF");
    expect(c.onlyRerun).toEqual(["tests/b.py"]);
    expect(c.onlyStored).toEqual([]);
  });

  test("two different runs that both differ from the stored result are FLAKY", async () => {
    const s = sequence(other, stored({ failing_test_files: [] }));
    expect((await driver.rerunCompare(same, s.run)).status).toBe("FLAKY");
  });
});

describe("clone", () => {
  function originWithTwoCommits(): { url: string; first: string; second: string } {
    const url = scratch("origin");
    const git = (...args: string[]) =>
      run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", ...args], url).trim();
    git("init", "-q", "-b", "main");
    writeFileSync(join(url, "f.txt"), "one");
    git("add", "f.txt");
    git("commit", "-q", "-m", "one");
    const first = git("rev-parse", "HEAD");
    writeFileSync(join(url, "f.txt"), "two");
    git("commit", "-q", "-am", "two");
    return { url, first, second: git("rev-parse", "HEAD") };
  }

  test("an existing work directory is moved to the pinned sha", () => {
    const origin = originWithTwoCommits();
    const root = scratch("clone");
    expect(driver.prepareClone(root, origin.url, origin.second).sha).toBe(origin.second);
    expect(driver.prepareClone(root, origin.url, origin.first).sha).toBe(origin.first);
    expect(readFileSync(join(root, "clean/f.txt"), "utf8")).toBe("one");
  });

  test("a pinned sha that the clone does not have fails", () => {
    const origin = originWithTwoCommits();
    const root = scratch("clone-missing");
    expect(() => driver.prepareClone(root, origin.url, "0".repeat(40))).toThrow(/git checkout/);
  });
});

describe("pins", () => {
  const FIXTURE_DIR = join(
    import.meta.dir,
    "../../crates/integration-tests/fixtures/python-oss-ground-truth",
  );
  const storedData = (repo: string) =>
    JSON.parse(readFileSync(join(FIXTURE_DIR, repo + ".json"), "utf8"));

  test("a clone without a pin is rejected before git runs", () => {
    const root = scratch("clone-unpinned");
    for (const pin of [null, undefined, "", "main", "49943b5a"]) {
      expect(() =>
        driver.prepareClone(root, "/nonexistent/origin", pin as unknown as string),
      ).toThrow(/full commit sha/);
    }
    expect(existsSync(join(root, "clean"))).toBe(false);
  });

  test("each repository has the full sha that its stored data records", () => {
    for (const [name, cfg] of Object.entries(driver.REPOS)) {
      expect(cfg.sha).toMatch(/^[0-9a-f]{40}$/);
      expect(cfg.sha).toBe(storedData(name).sha);
    }
  });

  test("the stored packages pin an install at the same sha only", () => {
    const stored = { sha: "a".repeat(40), packages: ["h11==0.16.0"] };
    expect(driver.pinnedPackages(stored, "a".repeat(40))).toEqual(["h11==0.16.0"]);
    expect(driver.pinnedPackages(stored, "b".repeat(40))).toEqual([]);
    expect(driver.pinnedPackages(null, "a".repeat(40))).toEqual([]);
  });
});

describe("install steps", () => {
  test("the flask steps use the lock file and have no local path", () => {
    const steps = driver.installSteps(driver.REPOS.flask, "/work/clean", "/work/venv");
    const text = steps
      .map((s) => driver.describeStep(s, { clean: "/work/clean", venv: "/work/venv" }))
      .join("\n");
    expect(text).toContain("uv sync --locked");
    expect(text).toContain("<venv>");
    expect(text).not.toContain("/work");
  });

  test("the httpx steps pin the named requirements and have no local path", () => {
    const clean = scratch("requirements");
    writeFiles(clean, {
      "requirements.txt": "-e .[cli]\nchardet==5.2.0\nmkdocs==1.6.1\npytest==8.4.1\n",
    });
    const steps = driver.installSteps(driver.REPOS.httpx, clean, "/work/venv");
    const text = steps.map((s) => driver.describeStep(s, { clean, venv: "/work/venv" })).join("\n");
    expect(text).toContain("pytest==8.4.1");
    expect(text).toContain("chardet==5.2.0");
    expect(text).not.toContain("mkdocs");
    expect(text).not.toContain("/work");
    expect(text).not.toContain(clean);
  });

  test("the httpx install passes a constraints file for the other packages", () => {
    const clean = scratch("constraints");
    writeFiles(clean, { "requirements.txt": "pytest==8.4.1\n" });
    const paths = { clean, venv: "/work/venv", constraints: "/work/constraints.txt" };
    const steps = driver.installSteps(driver.REPOS.httpx, clean, "/work/venv", paths.constraints);
    const text = steps.map((s) => driver.describeStep(s, paths)).join("\n");
    expect(text).toContain("-c <constraints>");
    expect(text).not.toContain("/work");
  });

  test("the httpx install has no constraints option without a constraints file", () => {
    const clean = scratch("no-constraints");
    writeFiles(clean, { "requirements.txt": "pytest==8.4.1\n" });
    const steps = driver.installSteps(driver.REPOS.httpx, clean, "/work/venv");
    expect(steps.flatMap((s) => s.cmd)).not.toContain("-c");
  });
});

describe("pytestArguments", () => {
  function build(): string[] {
    return driver.pytestArguments(
      "/work/venv",
      "/work/runs/t.junit.xml",
      "/work/runs/t.cases.json",
    );
  }

  test("the marker expression skips network tests", () => {
    const args = build();
    const at = args.indexOf("-m", args.indexOf("pytest"));
    expect(args[at + 1]).toBe("not network");
  });

  test("the other arguments keep their order", () => {
    const args = build();
    args.splice(args.indexOf("-m", args.indexOf("pytest")), 2);
    expect(args).toEqual([
      "/work/venv/bin/python",
      "-m",
      "pytest",
      "-q",
      "-p",
      "no:cacheprovider",
      "-p",
      "soll_ground_truth",
      "--soll-ground-truth-out=/work/runs/t.cases.json",
      "--continue-on-collection-errors",
      "-o",
      "junit_family=xunit1",
      "--junitxml=/work/runs/t.junit.xml",
    ]);
  });
});

describe("with pytest", () => {
  let venv: string;

  beforeAll(() => {
    venv = join(scratch("venv"), "venv");
    run(["uv", "venv", "-q", venv]);
    run(["uv", "pip", "install", "-q", "-p", venv, "pytest==8.4.1"]);
  }, 180_000);

  function makeEnv(files: Files, timeoutMs = 120_000): driver.Env {
    const root = scratch("env");
    const clean = join(root, "clean");
    writeFiles(clean, files);
    return { root, cfg: CFG, venv, clean, timeoutMs };
  }

  function copyOfClean(env: driver.Env, tag: string): string {
    return driver.copyTree(env, tag);
  }

  test("an inherited test and an imported test belong to the file that collects them", async () => {
    const env = makeEnv({
      "tests/__init__.py": "",
      "tests/helpers/__init__.py": "",
      "tests/helpers/base.py": "class Base:\n    def test_inherited(self):\n        assert True\n",
      "tests/test_a.py": "from tests.helpers.base import Base\n\n\nclass TestA(Base):\n    pass\n",
      "tests/test_b.py": "from tests.test_c import test_shared\n\n\ndef test_own():\n    pass\n",
      "tests/test_c.py": "def test_shared():\n    pass\n",
    });
    const result = await driver.runPytest(env, copyOfClean(env, "t"), "t");
    expect(result.report!.cases.map((c) => c.id).sort()).toEqual([
      "tests/test_a.py::TestA::test_inherited",
      "tests/test_b.py::test_own",
      "tests/test_b.py::test_shared",
      "tests/test_c.py::test_shared",
    ]);
    expect(driver.analyzeBaseline([result.report!]).testFiles).toEqual([
      "tests/test_a.py",
      "tests/test_b.py",
      "tests/test_c.py",
    ]);
  }, 120_000);

  test("proxy and terminal variables of the parent do not reach pytest", async () => {
    const env = makeEnv({
      "tests/test_env.py":
        'import os\n\n\ndef test_no_leak():\n    names = ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy", "NO_PROXY", "COLUMNS", "NO_COLOR"]\n    assert [n for n in names if n in os.environ] == []\n',
    });
    const result = await withEnv(
      {
        HTTPS_PROXY: "http://x:1",
        HTTP_PROXY: "http://x:1",
        NO_PROXY: "y",
        COLUMNS: "20",
        NO_COLOR: "1",
      },
      () => driver.runPytest(env, copyOfClean(env, "t"), "t"),
    );
    expect(result.report).not.toBeNull();
    expect(result.report!.cases.filter((c) => c.bad)).toEqual([]);
    expect(result.report!.cases).toHaveLength(1);
  }, 120_000);

  test("a stale report file does not hide a startup failure", async () => {
    const env = makeEnv({
      "conftest.py": 'raise RuntimeError("root conftest")\n',
      "tests/test_a.py": "def test_a():\n    pass\n",
    });
    const runs = join(env.root, "runs");
    mkdirSync(runs, { recursive: true });
    writeFileSync(
      join(runs, "t.junit.xml"),
      '<testsuites><testsuite tests="1" failures="0" errors="0" skipped="0"><testcase classname="tests.test_a" name="test_a" file="tests/test_a.py"/></testsuite></testsuites>',
    );
    writeFileSync(join(runs, "t.cases.json"), '[{"id": "tests/test_a.py::test_a", "bad": false}]');
    const result = await driver.runPytest(env, copyOfClean(env, "t"), "t");
    expect(result.exitCode).toBe(4);
    expect(result.report).toBeNull();
  }, 120_000);

  test("a startup failure in a mutation gives the status startup-failure", async () => {
    const env = makeEnv({ "conftest.py": "", "tests/test_a.py": "def test_a():\n    pass\n" });
    const mutation: driver.Mutation = {
      id: "raise-at-import:conftest.py",
      file: "conftest.py",
      kind: "raise-at-import",
    };
    const raw = await driver.runMutation(env, mutation, ["tests/test_a.py"], "t");
    expect(raw.status).toBe("startup-failure");
    expect(raw.unseenFiles).toEqual(["tests/test_a.py"]);
  }, 120_000);

  test("a hanging test ends with a timeout and its child process group is killed", async () => {
    const env = makeEnv(
      {
        "tests/test_hang.py":
          'import subprocess\nimport sys\nimport time\n\n\ndef test_hang():\n    child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(120)"])\n    with open("child.pid", "w") as f:\n        f.write(str(child.pid))\n    time.sleep(90)\n',
      },
      30_000,
    );
    const tree = copyOfClean(env, "t");
    let childPid = 0;
    try {
      const result = await driver.runPytest(env, tree, "t");
      childPid = Number(readFileSync(join(tree, "child.pid"), "utf8"));
      await Bun.sleep(300);
      expect(isAlive(childPid)).toBe(false);
      expect(result.timedOut).toBe(true);
      expect(result.report).toBeNull();
    } finally {
      if (childPid > 0 && isAlive(childPid)) process.kill(childPid, "SIGKILL");
    }
  }, 120_000);

  test("a timeout in a mutation gives the status timeout", async () => {
    const env = makeEnv(
      { "tests/test_hang.py": "import time\n\n\ndef test_hang():\n    time.sleep(25)\n" },
      3000,
    );
    const mutation: driver.Mutation = {
      id: "corrupt-data:tests/data.txt",
      file: "tests/data.txt",
      kind: "corrupt-data",
    };
    writeFileSync(join(env.clean, "tests/data.txt"), "x");
    const raw = await driver.runMutation(env, mutation, ["tests/test_hang.py"], "t");
    expect(raw.status).toBe("timeout");
    expect(raw.unseenFiles).toEqual(["tests/test_hang.py"]);
  }, 120_000);

  test("the import check accepts a work directory behind a symlink", () => {
    const link = join(scratch("link"), "root");
    symlinkSync(scratch("real"), link);
    const clean = join(link, "clean");
    writeFiles(clean, { "pkg/__init__.py": "" });
    const env: driver.Env = { root: link, cfg: CFG, venv, clean, timeoutMs: 1000 };
    expect(() => driver.assertImportsFromCopy(env)).not.toThrow();
    expect(existsSync(join(link, "copies", "probe"))).toBe(false);
  });

  test("the import check fails when the package comes from the installed environment", () => {
    const env = makeEnv({ "tests/test_a.py": "" });
    env.cfg = { ...CFG, pkgDir: "installedonly" };
    const sitePackages = run([
      join(venv, "bin/python"),
      "-c",
      "import site; print(site.getsitepackages()[0])",
    ]).trim();
    const installed = join(sitePackages, "installedonly");
    writeFiles(sitePackages, { "installedonly/__init__.py": "" });
    try {
      expect(() => driver.assertImportsFromCopy(env)).toThrow(/not imported from the copy/);
    } finally {
      rmSync(installed, { recursive: true, force: true });
    }
  });

  test("freezePackages lists the installed packages with versions", () => {
    expect(driver.freezePackages(venv)).toContain("pytest==8.4.1");
  });
});
