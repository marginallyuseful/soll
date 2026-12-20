import { describe, expect, test } from "bun:test";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import * as driver from "../python-ground-truth";
import type { Expected, Mutation, MutationResult, RunOutput } from "../python-ground-truth";

const TEST_FILES = ["tests/test_a.py", "tests/test_b.py", "tests/sub/test_c.py"];

function tempDir(): string {
  return mkdtempSync(join(tmpdir(), "pygt-unit-"));
}

function writeTree(root: string, files: Record<string, string>): void {
  for (const [rel, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, rel)), { recursive: true });
    writeFileSync(join(root, rel), text);
  }
}

function junit(cases: string[]): string {
  return `<?xml version="1.0" encoding="utf-8"?><testsuites><testsuite name="pytest">${cases.join("")}</testsuite></testsuites>`;
}

function passed(classname: string, name = "test_x"): string {
  return `<testcase classname="${classname}" name="${name}" time="0.001" />`;
}

function failed(classname: string, name = "test_x"): string {
  return `<testcase classname="${classname}" name="${name}" time="0.001"><failure message="boom">trace</failure></testcase>`;
}

function skipped(classname: string, name = "test_x"): string {
  return `<testcase classname="${classname}" name="${name}" time="0.001"><skipped type="pytest.skip" message="why">skip</skipped></testcase>`;
}

function run(overrides: Partial<RunOutput>): RunOutput {
  return { exitCode: 0, xml: null, log: "", ...overrides };
}

function mutation(overrides: Partial<Mutation>): Mutation {
  return {
    id: "m",
    file: "src/a.py",
    kind: "break-return",
    find: "x",
    replace: "y",
    pattern: 1,
    ...overrides,
  };
}

const ALL_PASS = junit([
  passed("tests.test_a"),
  passed("tests.test_b"),
  passed("tests.sub.test_c"),
]);

describe("parseArgs", () => {
  test("rejects a jobs value that is not a number", () => {
    expect(() => driver.parseArgs(["--check", "--jobs", "abc"])).toThrow(/--jobs/);
  });

  test("rejects a jobs value of zero", () => {
    expect(() => driver.parseArgs(["--check", "--jobs", "0"])).toThrow(/--jobs/);
  });

  test("rejects --only without a value", () => {
    expect(() => driver.parseArgs(["--check", "--only"])).toThrow(/--only needs a value/);
  });

  test("rejects --write together with --only", () => {
    expect(() => driver.parseArgs(["--write", "--only", "a"])).toThrow(
      /--write cannot be combined with --only/,
    );
  });

  test("uses a timeout of 120 seconds by default", () => {
    expect((driver.parseArgs(["--check"]) as { timeout?: number }).timeout).toBe(120);
  });

  test("reads --timeout", () => {
    expect((driver.parseArgs(["--check", "--timeout", "5"]) as { timeout?: number }).timeout).toBe(
      5,
    );
  });

  test("rejects a timeout that is not a positive integer", () => {
    expect(() => driver.parseArgs(["--check", "--timeout", "0"])).toThrow(/--timeout/);
    expect(() => driver.parseArgs(["--check", "--timeout", "x"])).toThrow(/--timeout/);
  });
});

describe("selectMutations", () => {
  test("names an unknown id from --only", () => {
    const all = [mutation({ id: "a" }), mutation({ id: "b" })];
    expect(() => driver.selectMutations(all, ["a", "nope"])).toThrow(/unknown mutation id: nope/);
  });

  test("keeps the known ids", () => {
    const all = [mutation({ id: "a" }), mutation({ id: "b" })];
    expect(driver.selectMutations(all, ["b"]).map((m) => m.id)).toEqual(["b"]);
  });
});

describe("listTestFiles", () => {
  test("lists test_*.py and *_test.py, and skips helpers", () => {
    const repo = tempDir();
    writeTree(repo, {
      "tests/test_a.py": "",
      "tests/b_test.py": "",
      "tests/helpers.py": "",
      "tests/conftest.py": "",
      "tests/sub/test_c.py": "",
      "tests/sub/c_helper.py": "",
    });
    expect(driver.listTestFiles(repo)).toEqual([
      "tests/b_test.py",
      "tests/sub/test_c.py",
      "tests/test_a.py",
    ]);
  });

  test("lists doctest text files under docs", () => {
    const repo = tempDir();
    writeTree(repo, {
      "pyproject.toml": '[tool.pytest.ini_options]\naddopts = "--doctest-glob=*.rst"\n',
      "tests/test_a.py": "",
      "docs/usage.rst": "",
      "docs/nested/more.rst": "",
      "docs/notes.txt": "",
    });
    expect(driver.listTestFiles(repo)).toEqual([
      "docs/nested/more.rst",
      "docs/usage.rst",
      "tests/test_a.py",
    ]);
  });
});

describe("listTestFiles: doctest globs", () => {
  test("follows each --doctest-glob in addopts, in tests and in docs", () => {
    const repo = tempDir();
    writeTree(repo, {
      "pyproject.toml":
        '[tool.pytest.ini_options]\naddopts = "-p x --doctest-glob=*.rst --doctest-glob=test*.txt"\n',
      "tests/test_a.py": "",
      "tests/test_notes.txt": "",
      "tests/notes.txt": "",
      "docs/usage.rst": "",
      "docs/test_more.txt": "",
    });
    expect(driver.listTestFiles(repo)).toEqual([
      "docs/test_more.txt",
      "docs/usage.rst",
      "tests/test_a.py",
      "tests/test_notes.txt",
    ]);
  });

  test("uses the pytest default test*.txt without a --doctest-glob", () => {
    const repo = tempDir();
    writeTree(repo, {
      "tests/test_a.py": "",
      "tests/test_notes.txt": "",
      "docs/usage.rst": "",
    });
    expect(driver.listTestFiles(repo)).toEqual(["tests/test_a.py", "tests/test_notes.txt"]);
  });

  test("reads the globs of a value with a space", () => {
    expect(driver.doctestGlobs('[tool.pytest.ini_options]\naddopts = "--doctest-glob *.rst --doctest-glob=test*.txt"')).toEqual(
      ["*.rst", "test*.txt"],
    );
  });
});

describe("casePaths", () => {
  test("does not map a testcase of an unlisted module to every file under its directory", () => {
    expect(
      driver.casePaths(
        { classname: "tests.helpers_test", name: "test_x", status: "failed" },
        TEST_FILES,
      ),
    ).toEqual([]);
  });

  test("maps a class based testcase to its file", () => {
    expect(
      driver.casePaths(
        { classname: "tests.test_a.TestOuter.TestInner", name: "test_x", status: "passed" },
        TEST_FILES,
      ),
    ).toEqual(["tests/test_a.py"]);
  });

  test("maps a testcase in a subdirectory", () => {
    expect(
      driver.casePaths(
        { classname: "tests.sub.test_c", name: "test_x", status: "passed" },
        TEST_FILES,
      ),
    ).toEqual(["tests/sub/test_c.py"]);
  });

  test("maps a collection error of a file", () => {
    expect(
      driver.casePaths({ classname: "", name: "tests.test_a", status: "failed" }, TEST_FILES),
    ).toEqual(["tests/test_a.py"]);
  });

  test("maps a collection error of a directory to the files under it", () => {
    expect(
      driver.casePaths({ classname: "", name: "tests.sub", status: "failed" }, TEST_FILES),
    ).toEqual(["tests/sub/test_c.py"]);
  });

  test("maps a doctest text file", () => {
    const files = [...TEST_FILES, "docs/usage.rst"];
    expect(
      driver.casePaths({ classname: "docs.usage.rst", name: "usage.rst", status: "failed" }, files),
    ).toEqual(["docs/usage.rst"]);
  });

  test("returns no file for a testcase without an id", () => {
    expect(driver.casePaths({ classname: "", name: "", status: "failed" }, TEST_FILES)).toEqual([]);
  });

  test("returns no file for a directory prefix of a non-empty classname", () => {
    expect(
      driver.casePaths({ classname: "tests.sub", name: "test_x", status: "failed" }, TEST_FILES),
    ).toEqual([]);
  });
});

describe("xmlDecode", () => {
  test("decodes numeric entities", () => {
    expect(driver.xmlDecode("a&#46;b&#x2E;c&#10;d")).toBe("a.b.c\nd");
  });

  test("does not decode twice", () => {
    expect(driver.xmlDecode("&amp;#46;")).toBe("&#46;");
  });
});

describe("parseJunit", () => {
  test("reads the status of each testcase", () => {
    const cases = driver.parseJunit(
      junit([passed("tests.test_a"), failed("tests.test_b"), skipped("tests.sub.test_c")]),
    );
    expect(cases.map((c) => c.status)).toEqual(["passed", "failed", "skipped"]);
  });

  test("reads an error element as failed", () => {
    const xml = junit([
      '<testcase classname="" name="tests.test_a" time="0"><error message="x">t</error></testcase>',
    ]);
    expect(driver.parseJunit(xml).map((c) => c.status)).toEqual(["failed"]);
  });
});

describe("classifyRun: unmapped testcases", () => {
  test("records an unmapped testcase as an error of the run", () => {
    const xml = junit([
      passed("tests.test_a"),
      passed("tests.test_b"),
      passed("tests.sub.test_c"),
      failed("tests.helpers_test"),
    ]);
    const report = driver.classifyRun(mutation({}), run({ exitCode: 1, xml }), TEST_FILES);
    expect(report.errors).toHaveLength(1);
    expect(report.errors[0]).toMatch(/cannot map testcase/);
    expect(report.errors[0]).toMatch(/tests\.helpers_test/);
  });

  test("records an unmapped testcase of the baseline as an error", () => {
    const xml = junit([
      passed("tests.test_a"),
      passed("tests.test_b"),
      passed("tests.sub.test_c"),
      passed("tests.other"),
    ]);
    const report = driver.classifyRun(null, run({ xml }), TEST_FILES);
    expect(report.errors.join("\n")).toMatch(/cannot map testcase/);
  });

  test("a failure in an unlisted module does not fail the other test files", () => {
    const xml = junit([
      passed("tests.test_a"),
      passed("tests.test_b"),
      passed("tests.sub.test_c"),
      failed("tests.helpers_test"),
    ]);
    const report = driver.classifyRun(mutation({}), run({ exitCode: 1, xml }), TEST_FILES);
    expect(report.result.failing_test_files).toEqual([]);
  });
});

describe("classifyRun: startup failures and infra errors", () => {
  const conftestLog =
    "ImportError while loading conftest '/x/conftest.py'.\nE   RuntimeError: boom";
  const pluginLog = 'ImportError: Error importing plugin "tests_support.early": boom';

  test("a conftest error with exit code 4 is a startup failure of all files", () => {
    const report = driver.classifyRun(
      mutation({}),
      run({ exitCode: 4, log: conftestLog }),
      TEST_FILES,
    );
    expect(report.result.outcome).toBe("startup-failure");
    expect(report.result.failing_test_files).toEqual([...TEST_FILES]);
    expect(report.errors).toEqual([]);
  });

  test("a plugin error with exit code 1 is a startup failure", () => {
    const report = driver.classifyRun(
      mutation({}),
      run({ exitCode: 1, log: pluginLog }),
      TEST_FILES,
    );
    expect(report.result.outcome).toBe("startup-failure");
  });

  test("a usage error with exit code 4 is a startup failure", () => {
    const report = driver.classifyRun(
      mutation({}),
      run({ exitCode: 4, log: "ERROR: file or directory not found: docs\n" }),
      TEST_FILES,
    );
    expect(report.result.outcome).toBe("startup-failure");
  });

  test("a killed process without a report is an infra error", () => {
    const report = driver.classifyRun(mutation({}), run({ exitCode: 137, log: "" }), TEST_FILES);
    expect(report.result.outcome).toBe("infra-error");
    expect(report.errors).toHaveLength(1);
  });

  test("a resolver failure with exit code 1 is an infra error", () => {
    const log = "error: Failed to resolve requirements: no matching version of pytest";
    const report = driver.classifyRun(mutation({}), run({ exitCode: 1, log }), TEST_FILES);
    expect(report.result.outcome).toBe("infra-error");
  });

  test("a conftest error with an exit code outside 1 to 4 is an infra error", () => {
    const report = driver.classifyRun(
      mutation({}),
      run({ exitCode: 137, log: conftestLog }),
      TEST_FILES,
    );
    expect(report.result.outcome).toBe("infra-error");
  });

  test("a timed out run is an infra error that names the timeout", () => {
    const report = driver.classifyRun(
      mutation({}),
      run({ exitCode: 137, log: conftestLog, timedOut: true }),
      TEST_FILES,
    );
    expect(report.result.outcome).toBe("infra-error");
    expect(report.errors.join("\n")).toMatch(/timed out/);
  });

  test("a baseline startup failure is an error", () => {
    const report = driver.classifyRun(null, run({ exitCode: 4, log: conftestLog }), TEST_FILES);
    expect(report.errors).toHaveLength(1);
  });
});

describe("classifyRun: exit codes with a report", () => {
  test.each([2, 3, 4])("exit code %i with a report is an error of the run", (exitCode) => {
    const report = driver.classifyRun(mutation({}), run({ exitCode, xml: ALL_PASS }), TEST_FILES);
    expect(report.errors.join("\n")).toMatch(new RegExp(`exit code ${exitCode}`));
  });

  test("exit code 1 with a failing testcase has no error", () => {
    const xml = junit([passed("tests.test_a"), failed("tests.test_b"), passed("tests.sub.test_c")]);
    const report = driver.classifyRun(mutation({}), run({ exitCode: 1, xml }), TEST_FILES);
    expect(report.errors).toEqual([]);
    expect(report.result.failing_test_files).toEqual(["tests/test_b.py"]);
    expect(report.result.outcome).toBe("failed");
  });

  test("a baseline with a failure is an error", () => {
    const xml = junit([passed("tests.test_a"), failed("tests.test_b"), passed("tests.sub.test_c")]);
    const report = driver.classifyRun(null, run({ exitCode: 1, xml }), TEST_FILES);
    expect(report.errors.length).toBeGreaterThan(0);
  });

  test("a test file without a testcase counts as failed", () => {
    const xml = junit([passed("tests.test_a"), passed("tests.sub.test_c")]);
    const report = driver.classifyRun(mutation({}), run({ exitCode: 0, xml }), TEST_FILES);
    expect(report.result.failing_test_files).toEqual(["tests/test_b.py"]);
  });
});

describe("classifyRun: skips", () => {
  test("a skipped testcase is not a failure and its file is recorded", () => {
    const xml = junit([
      passed("tests.test_a"),
      skipped("tests.test_b"),
      passed("tests.sub.test_c"),
    ]);
    const report = driver.classifyRun(mutation({}), run({ exitCode: 0, xml }), TEST_FILES);
    expect(report.result.outcome).toBe("no-failure");
    expect(report.result.failing_test_files).toEqual([]);
    expect(report.result.skipped_test_files).toEqual(["tests/test_b.py"]);
  });

  test("a module level skip with an empty classname is recorded", () => {
    const xml = junit([
      passed("tests.test_a"),
      '<testcase classname="" name="tests.test_b" time="0"><skipped type="pytest.skip" message="m">s</skipped></testcase>',
      passed("tests.sub.test_c"),
    ]);
    const report = driver.classifyRun(mutation({}), run({ exitCode: 0, xml }), TEST_FILES);
    expect(report.result.skipped_test_files).toEqual(["tests/test_b.py"]);
    expect(report.result.failing_test_files).toEqual([]);
  });

  test("a file with a failure and a skip is only in the failing list", () => {
    const xml = junit([
      failed("tests.test_a"),
      skipped("tests.test_a", "test_y"),
      passed("tests.test_b"),
      passed("tests.sub.test_c"),
    ]);
    const report = driver.classifyRun(mutation({}), run({ exitCode: 1, xml }), TEST_FILES);
    expect(report.result.failing_test_files).toEqual(["tests/test_a.py"]);
    expect(report.result.skipped_test_files ?? []).toEqual([]);
  });

  test("a run without a skip has no skipped field", () => {
    const report = driver.classifyRun(
      mutation({}),
      run({ exitCode: 0, xml: ALL_PASS }),
      TEST_FILES,
    );
    expect("skipped_test_files" in report.result).toBe(false);
  });

  test("a baseline with a skip is an error", () => {
    const xml = junit([
      passed("tests.test_a"),
      skipped("tests.test_b"),
      passed("tests.sub.test_c"),
    ]);
    const report = driver.classifyRun(null, run({ exitCode: 0, xml }), TEST_FILES);
    expect(report.errors.length).toBeGreaterThan(0);
  });
});

describe("findProblems", () => {
  const failedResult: MutationResult = {
    outcome: "failed",
    failing_test_files: ["tests/test_a.py"],
  };
  const noFailure: MutationResult = { outcome: "no-failure", failing_test_files: [] };

  test("flags an infra error", () => {
    const infra: MutationResult = { outcome: "infra-error", failing_test_files: [] };
    expect(driver.findProblems([mutation({ id: "m1" })], [infra]).join("\n")).toMatch(
      /m1: infra error/,
    );
  });

  test("flags a mutation that breaks and skips nothing", () => {
    expect(driver.findProblems([mutation({ id: "m1" })], [noFailure]).join("\n")).toMatch(
      /m1: mutation broke no test/,
    );
  });

  test("accepts a mutation that only skips a test file", () => {
    const onlySkip: MutationResult = {
      outcome: "no-failure",
      failing_test_files: [],
      skipped_test_files: ["tests/test_a.py"],
    };
    expect(driver.findProblems([mutation({ id: "m1" })], [onlySkip])).toEqual([]);
  });

  test("flags a control that fails a test", () => {
    const control = mutation({ id: "c1", expect: "no-failure" });
    expect(driver.findProblems([control], [failedResult]).join("\n")).toMatch(
      /c1: control failed tests/,
    );
  });

  test("accepts a failing mutation and a passing control", () => {
    const control = mutation({ id: "c1", expect: "no-failure" });
    expect(
      driver.findProblems([mutation({ id: "m1" }), control], [failedResult, noFailure]),
    ).toEqual([]);
  });
});

describe("runCommand", () => {
  test("kills a command that exceeds the timeout", async () => {
    const started = Date.now();
    const out = await driver.runCommand(["sh", "-c", "sleep 5; echo late"], tmpdir(), {}, 300);
    expect(out.timedOut).toBe(true);
    expect(Date.now() - started).toBeLessThan(3000);
  });

  test("returns the exit code and the log of a command within the timeout", async () => {
    const out = await driver.runCommand(
      ["sh", "-c", "echo out; echo err 1>&2; exit 3"],
      tmpdir(),
      {},
      5000,
    );
    expect(out.timedOut).toBe(false);
    expect(out.exitCode).toBe(3);
    expect(out.log).toContain("out");
    expect(out.log).toContain("err");
  });
});

describe("childEnv", () => {
  const host = {
    PATH: "/bin",
    HOME: "/home/x",
    PYTEST_PLUGINS: "p",
    PYTEST_DISABLE_PLUGIN_AUTOLOAD: "1",
    PYTEST_ADDOPTS: "-x",
    VIRTUAL_ENV: "/v",
    UV_CACHE_DIR: "/c",
    UV_PYTHON: "3.9",
    PYTHONPATH: "/p",
  };

  test("removes PYTEST_*, VIRTUAL_ENV and UV_* from the host environment", () => {
    const env = driver.childEnv(host);
    expect(Object.keys(env).filter((k) => /^(PYTEST_|UV_)/.test(k))).toEqual([]);
    expect(env.VIRTUAL_ENV).toBeUndefined();
  });

  test("removes the host PYTHON* settings", () => {
    const env = driver.childEnv({
      PATH: "/bin",
      PYTHONWARNINGS: "error",
      PYTHONSAFEPATH: "1",
      PYTHONDEVMODE: "1",
      PYTHONHASHSEED: "7",
    });
    expect(Object.keys(env).sort()).toEqual(["PATH", "PYTHONDONTWRITEBYTECODE", "PYTHONPATH"]);
  });

  test("removes the host MYPY* settings", () => {
    const env = driver.childEnv({
      PATH: "/bin",
      MYPYPATH: "/shadow",
      MYPY_CACHE_DIR: "/cache",
      MYPY_FORCE_COLOR: "1",
    });
    expect(Object.keys(env).sort()).toEqual(["PATH", "PYTHONDONTWRITEBYTECODE", "PYTHONPATH"]);
  });

  test("keeps the other variables and clears PYTHONPATH", () => {
    const env = driver.childEnv(host);
    expect(env.PATH).toBe("/bin");
    expect(env.HOME).toBe("/home/x");
    expect(env.PYTHONPATH).toBe("");
    expect(env.PYTHONDONTWRITEBYTECODE).toBe("1");
  });
});

describe("pytestCommand", () => {
  test("pins the Python version right after uv run", () => {
    const cmd = driver.pytestCommand("/x.xml");
    expect(cmd.slice(0, 5)).toEqual([
      "uv",
      "run",
      "--no-config",
      "--python",
      (driver as { PYTHON_VERSION?: string }).PYTHON_VERSION as string,
    ]);
    expect((driver as { PYTHON_VERSION?: string }).PYTHON_VERSION).toBe("3.12.3");
  });
});

describe("pytestCommand: pytest-mock", () => {
  test("installs the pinned pytest-mock", () => {
    const cmd = driver.pytestCommand("/x.xml");
    const i = cmd.indexOf("pytest-mock==3.15.1");
    expect(i).toBeGreaterThan(0);
    expect(cmd[i - 1]).toBe("--with");
  });
});

describe("pytestCommand: uv config", () => {
  test("does not read a user or project uv config", () => {
    expect(driver.pytestCommand("/x.xml").slice(0, 3)).toEqual(["uv", "run", "--no-config"]);
  });
});

describe("copyTracked", () => {
  test("copies the files that git tracks and skips untracked and ignored files", () => {
    const src = tempDir();
    writeTree(src, {
      ".gitignore": ".venv/\n",
      "tests/test_a.py": "A = 1\n",
      "src/pkg/mod.py": "M = 1\n",
    });
    expect(Bun.spawnSync(["git", "init", "-q"], { cwd: src }).exitCode).toBe(0);
    expect(Bun.spawnSync(["git", "add", "."], { cwd: src }).exitCode).toBe(0);
    writeTree(src, { "tests/test_tmp.py": "", ".venv/lib.py": "" });
    const dst = join(tempDir(), "repo");
    driver.copyTracked(src, dst);
    expect(driver.listTestFiles(dst)).toEqual(["tests/test_a.py"]);
    expect(readFileSync(join(dst, "src/pkg/mod.py"), "utf8")).toBe("M = 1\n");
    expect(existsSync(join(dst, ".venv"))).toBe(false);
  });

  test("fails outside a git work tree", () => {
    const src = tempDir();
    writeTree(src, { "a.py": "" });
    expect(() => driver.copyTracked(src, join(tempDir(), "repo"))).toThrow(/git ls-files failed/);
  });
});

describe("applyEdit", () => {
  test("replaces text that occurs once", () => {
    const root = tempDir();
    writeTree(root, { "src/a.py": "VALUE = 1\n" });
    driver.applyEdit(root, mutation({ file: "src/a.py", find: "1", replace: "2" }));
    expect(readFileSync(join(root, "src/a.py"), "utf8")).toBe("VALUE = 2\n");
  });

  test("add-file creates a file and its parent directories", () => {
    const root = tempDir();
    const m = {
      id: "add",
      file: "src/pkg/new.py",
      kind: "add-file",
      content: "VALUE = 1\n",
      pattern: 1,
    } as unknown as Mutation;
    driver.applyEdit(root, m);
    expect(readFileSync(join(root, "src/pkg/new.py"), "utf8")).toBe("VALUE = 1\n");
  });

  test("add-file refuses to overwrite an existing file", () => {
    const root = tempDir();
    writeTree(root, { "src/a.py": "x" });
    const m = {
      id: "add",
      file: "src/a.py",
      kind: "add-file",
      content: "y",
      pattern: 1,
    } as unknown as Mutation;
    expect(() => driver.applyEdit(root, m)).toThrow(/already exists/);
    expect(existsSync(join(root, "src/a.py"))).toBe(true);
  });

  test("delete-file removes an existing file", () => {
    const root = tempDir();
    writeTree(root, { "src/a.py": "x", "src/b.py": "y" });
    const m = { id: "del", file: "src/a.py", kind: "delete-file", pattern: 1 } as Mutation;
    driver.applyEdit(root, m);
    expect(existsSync(join(root, "src/a.py"))).toBe(false);
    expect(existsSync(join(root, "src/b.py"))).toBe(true);
  });

  test("delete-file refuses a missing file", () => {
    const root = tempDir();
    const m = { id: "del", file: "src/a.py", kind: "delete-file", pattern: 1 } as Mutation;
    expect(() => driver.applyEdit(root, m)).toThrow(/file not found/);
  });
});

describe("prepareRun", () => {
  test("lists the candidates of the mutated config", () => {
    const source = tempDir();
    writeTree(source, {
      "pyproject.toml": '[tool.pytest.ini_options]\ntestpaths = ["tests"]\n',
      "tests/test_a.py": "",
      "tests/check_b.py": "",
      [driver.OVERSIZED_MODULE]: "",
    });
    const root = join(tempDir(), "repo");
    const m = {
      id: "glob",
      file: "pyproject.toml",
      kind: "break-return",
      find: 'testpaths = ["tests"]',
      replace: 'testpaths = ["tests"]\npython_files = ["test_*.py", "check_*.py"]',
      pattern: 1,
    } as Mutation;
    expect(driver.prepareRun(source, root, m)).toEqual(["tests/check_b.py", "tests/test_a.py"]);
    expect(driver.prepareRun(source, join(tempDir(), "repo"), null)).toEqual(["tests/test_a.py"]);
  });

  test("grows the oversized module above 2 MiB before the mutation", () => {
    const source = tempDir();
    const head = '"""big."""\n\n\ndef big_value():\n    return 42\n';
    writeTree(source, { [driver.OVERSIZED_MODULE]: head });
    const root = join(tempDir(), "repo");
    const m = {
      id: "big",
      file: driver.OVERSIZED_MODULE,
      kind: "break-return",
      find: "return 42",
      replace: "return 0",
      pattern: 1,
    } as Mutation;
    driver.prepareRun(source, root, m);
    const text = readFileSync(join(root, driver.OVERSIZED_MODULE), "utf8");
    expect(Buffer.byteLength(text)).toBeGreaterThan(2 * 1024 * 1024);
    expect(text.startsWith(head.replace("return 42", "return 0"))).toBe(true);
    expect(readFileSync(join(source, driver.OVERSIZED_MODULE), "utf8")).toBe(head);
  });

  test("applies the mutation to the grown module, not to the head", () => {
    const source = tempDir();
    writeTree(source, { [driver.OVERSIZED_MODULE]: '"""big."""\n' });
    const root = join(tempDir(), "repo");
    const m = {
      id: "padding",
      file: driver.OVERSIZED_MODULE,
      kind: "break-return",
      find: 'PADDING = "',
      replace: 'PADDING = "z',
      pattern: 1,
    } as Mutation;
    driver.prepareRun(source, root, m);
    expect(readFileSync(join(root, driver.OVERSIZED_MODULE), "utf8")).toContain('PADDING = "za');
  });

  test("fails when the oversized module is missing", () => {
    const source = tempDir();
    writeTree(source, { "tests/test_a.py": "" });
    expect(() => driver.prepareRun(source, join(tempDir(), "repo"), null)).toThrow(
      driver.OVERSIZED_MODULE,
    );
  });
});

describe("loadMutations", () => {
  function load(entries: unknown[]): Mutation[] {
    const dir = tempDir();
    const path = join(dir, "mutations.json");
    writeFileSync(path, JSON.stringify(entries));
    return driver.loadMutations(path);
  }

  test("accepts an add-file entry with path and content", () => {
    const list = load([
      { id: "add", file: "src/new.py", kind: "add-file", content: "X = 1\n", pattern: 3 },
    ]);
    expect(list).toHaveLength(1);
  });

  test("accepts a delete-file entry with a path only", () => {
    const list = load([{ id: "del", file: "src/a.py", kind: "delete-file", pattern: 3 }]);
    expect(list).toHaveLength(1);
  });

  for (const field of ["find", "replace", "content"]) {
    test(`rejects a delete-file entry with ${field}`, () => {
      expect(() =>
        load([{ id: "del", file: "src/a.py", kind: "delete-file", [field]: "x", pattern: 3 }]),
      ).toThrow(/delete-file takes no content, find or replace/);
    });
  }

  test("rejects an add-file entry without content", () => {
    expect(() => load([{ id: "add", file: "src/new.py", kind: "add-file", pattern: 3 }])).toThrow(
      /bad field content/,
    );
  });

  test("rejects an edit entry without find", () => {
    expect(() =>
      load([{ id: "e", file: "src/a.py", kind: "break-return", replace: "y", pattern: 3 }]),
    ).toThrow(/bad field find/);
  });

  test("rejects an unknown gap marker", () => {
    expect(() =>
      load([
        { id: "e", file: "a.py", kind: "break-return", find: "x", replace: "y", pattern: 3, gap: "exec_import" },
      ]),
    ).toThrow(/unknown gap marker exec_import/);
  });

  test("accepts a known gap marker", () => {
    const list = load([
      { id: "e", file: "a.py", kind: "break-return", find: "x", replace: "y", pattern: 3, gap: "test-order" },
    ]);
    expect(list[0].gap).toBe("test-order");
  });

  test("rejects setup-py-pytest11 as a gap marker, because the design gives soll a runAll for it", () => {
    expect(() =>
      load([
        { id: "e", file: "a.py", kind: "break-return", find: "x", replace: "y", pattern: 3, gap: "setup-py-pytest11" },
      ]),
    ).toThrow(/unknown gap marker setup-py-pytest11/);
  });

  test("rejects an expect value other than no-failure", () => {
    expect(() =>
      load([
        { id: "e", file: "a.py", kind: "break-return", find: "x", replace: "y", pattern: 3, expect: "no_failure" },
      ]),
    ).toThrow(/unknown expect value no_failure/);
  });

  test("rejects a duplicate id", () => {
    const entry = {
      id: "e",
      file: "src/a.py",
      kind: "break-return",
      find: "x",
      replace: "y",
      pattern: 3,
    };
    expect(() => load([entry, entry])).toThrow(/duplicate mutation id/);
  });
});

describe("diffExpected", () => {
  const base: Expected = {
    pytest: "8.4.2",
    python: "3.12",
    baseline_test_files: ["tests/test_a.py"],
    mutations: { m1: { outcome: "failed", failing_test_files: ["tests/test_a.py"], gap: "g" } },
  } as Expected;

  test("ignores the key order of a mutation record", () => {
    const reordered = {
      ...base,
      mutations: { m1: { gap: "g", failing_test_files: ["tests/test_a.py"], outcome: "failed" } },
    } as Expected;
    expect(driver.diffExpected(reordered, base, false)).toEqual([]);
  });

  test("reports a changed failing list", () => {
    const changed = {
      ...base,
      mutations: { m1: { outcome: "failed", failing_test_files: [], gap: "g" } },
    } as Expected;
    expect(driver.diffExpected(base, changed, false)).toHaveLength(1);
  });

  test("reports a changed python pin", () => {
    expect(
      driver.diffExpected(base, { ...base, python: "3.13" } as Expected, false).join("\n"),
    ).toMatch(/python pin/);
  });

  test("reports a mutation that exists on one side only", () => {
    expect(driver.diffExpected(base, { ...base, mutations: {} }, false)).toHaveLength(1);
  });

  test("a partial run compares only the ids it ran", () => {
    expect(driver.diffExpected(base, { ...base, mutations: {} }, true)).toEqual([]);
  });
});

describe("listTestFiles: python_files", () => {
  test("follows python_files of the pytest config", () => {
    const repo = tempDir();
    writeTree(repo, {
      "pyproject.toml": '[tool.pytest.ini_options]\npython_files = ["check_*.py"]\n',
      "tests/check_a.py": "",
      "tests/test_b.py": "",
      "tests/c_test.py": "",
    });
    expect(driver.listTestFiles(repo)).toEqual(["tests/check_a.py"]);
  });

  test("reads a python_files string with many globs", () => {
    const repo = tempDir();
    writeTree(repo, {
      "pyproject.toml": '[tool.pytest.ini_options]\npython_files = "check_*.py test_*.py"\n',
      "tests/check_a.py": "",
      "tests/test_b.py": "",
      "tests/c_test.py": "",
    });
    expect(driver.listTestFiles(repo)).toEqual(["tests/check_a.py", "tests/test_b.py"]);
  });
});

describe("listTestFiles: -o python_files in addopts", () => {
  test("pytest ignores an -o override in addopts, so python_files of the config stays", () => {
    const repo = tempDir();
    writeTree(repo, {
      "pyproject.toml":
        '[tool.pytest.ini_options]\npython_files = ["test_*.py"]\naddopts = "-q -o python_files=check_*.py"\n',
      "tests/check_a.py": "",
      "tests/test_b.py": "",
    });
    expect(driver.listTestFiles(repo)).toEqual(["tests/test_b.py"]);
  });
});

describe("listTestFiles: --doctest-modules", () => {
  test("lists each .py file under the test roots, conftest.py included", () => {
    const repo = tempDir();
    writeTree(repo, {
      "pyproject.toml": '[tool.pytest.ini_options]\naddopts = "--doctest-modules"\n',
      "tests/test_a.py": "",
      "tests/helpers.py": "",
      "tests/sub/conftest.py": "",
      "tests/sub/__init__.py": "",
      "tests/data/x.json": "",
      "src/pkg/mod.py": "",
    });
    expect(driver.listTestFiles(repo)).toEqual([
      "tests/helpers.py",
      "tests/sub/__init__.py",
      "tests/sub/conftest.py",
      "tests/test_a.py",
    ]);
  });
});

describe("doctestGlobs: addopts only", () => {
  test("ignores a --doctest-glob outside addopts", () => {
    const config =
      '[tool.pytest.ini_options]\n# addopts = "--doctest-glob=*.md"\naddopts = "-p x"\n';
    expect(driver.doctestGlobs(config)).toEqual(["test*.txt"]);
  });

  test("reads the list form of addopts", () => {
    const config = '[tool.pytest.ini_options]\naddopts = ["--doctest-glob", "*.md", "--doctest-glob=*.rst"]\n';
    expect(driver.doctestGlobs(config)).toEqual(["*.md", "*.rst"]);
  });
});

describe("filesWithCases", () => {
  test("returns the files that have a testcase in the report", () => {
    const files = ["tests/test_a.py", "tests/helpers.py", "tests/conftest.py"];
    const xml = junit([passed("tests.test_a"), passed("tests.helpers", "tests.helpers.add")]);
    expect(driver.filesWithCases(xml, files)).toEqual(["tests/helpers.py", "tests/test_a.py"]);
  });
});

describe("classifyRun: required files", () => {
  const files = ["tests/test_a.py", "tests/helpers.py", "tests/conftest.py"];

  test("a listed file outside the required files does not fail without a testcase", () => {
    const xml = junit([passed("tests.test_a")]);
    const report = driver.classifyRun(mutation({}), run({ xml }), files, ["tests/test_a.py"]);
    expect(report.result.failing_test_files).toEqual([]);
    expect(report.errors).toEqual([]);
  });

  test("a failing testcase of a listed file outside the required files fails that file", () => {
    const xml = junit([passed("tests.test_a"), failed("", "tests.conftest")]);
    const report = driver.classifyRun(mutation({}), run({ exitCode: 1, xml }), files, [
      "tests/test_a.py",
    ]);
    expect(report.result.failing_test_files).toEqual(["tests/conftest.py"]);
  });

  test("a startup failure fails the required files", () => {
    const log = "ImportError while loading conftest '/r/conftest.py'.";
    const report = driver.classifyRun(mutation({}), run({ exitCode: 4, log }), files, [
      "tests/test_a.py",
    ]);
    expect(report.result.failing_test_files).toEqual(["tests/test_a.py"]);
  });
});

describe("loadMutations: raise-at-call", () => {
  test("accepts the kind raise-at-call", () => {
    const dir = tempDir();
    const path = join(dir, "mutations.json");
    writeFileSync(
      path,
      JSON.stringify([
        { id: "a", file: "x.py", kind: "raise-at-call", find: "a", replace: "b", pattern: 1 },
      ]),
    );
    expect(driver.loadMutations(path)).toHaveLength(1);
  });
});

describe("copyTracked: working tree", () => {
  function trackedRepo(): string {
    const src = tempDir();
    writeTree(src, { "tests/test_a.py": "A = 1\n", "tests/test_gone.py": "" });
    expect(Bun.spawnSync(["git", "init", "-q"], { cwd: src }).exitCode).toBe(0);
    expect(Bun.spawnSync(["git", "add", "."], { cwd: src }).exitCode).toBe(0);
    return src;
  }

  test("skips a tracked file that the working tree deleted", () => {
    const src = trackedRepo();
    Bun.spawnSync(["rm", join(src, "tests/test_gone.py")]);
    const dst = join(tempDir(), "repo");
    driver.copyTracked(src, dst);
    expect(driver.listTestFiles(dst)).toEqual(["tests/test_a.py"]);
  });

  test("ignores GIT_DIR and GIT_WORK_TREE of the host", () => {
    const src = trackedRepo();
    const saved = { dir: process.env.GIT_DIR, tree: process.env.GIT_WORK_TREE };
    process.env.GIT_DIR = join(tempDir(), "elsewhere.git");
    process.env.GIT_WORK_TREE = tempDir();
    try {
      const dst = join(tempDir(), "repo");
      driver.copyTracked(src, dst);
      expect(driver.listTestFiles(dst)).toEqual(["tests/test_a.py", "tests/test_gone.py"]);
    } finally {
      if (saved.dir === undefined) delete process.env.GIT_DIR;
      else process.env.GIT_DIR = saved.dir;
      if (saved.tree === undefined) delete process.env.GIT_WORK_TREE;
      else process.env.GIT_WORK_TREE = saved.tree;
    }
  });
});

describe("pytestCommand: pins and plugins", () => {
  test("pins pytest and its dependencies", () => {
    const cmd = driver.pytestCommand("/x.xml");
    for (const pin of ["pytest==8.4.2", "pluggy==1.7.0", "iniconfig==2.3.1", "packaging==26.4"])
      expect(cmd[cmd.indexOf(pin) - 1]).toBe("--with");
  });

  test("installs each subproject as editable", () => {
    const cmd = driver.pytestCommand("/x.xml");
    const editables = cmd.flatMap((arg, i) => (cmd[i - 1] === "--with-editable" ? [arg] : []));
    expect(editables).toEqual([
      "./localplug",
      "./buildsrc",
      "./poetryplug",
      "./cfgplug",
    ]);
  });
});

const configlessGit = { GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_NOSYSTEM: "1" };

describe("childEnv and the fixture environment", () => {
  test("drops each variable that the fixture reads", () => {
    const host = Object.fromEntries(driver.FIXTURE_ENVIRONMENT_NAMES.map((name) => [name, "host"]));
    expect(driver.childEnv({ ...host, PATH: "/bin" })).toEqual({
      PATH: "/bin",
      PYTHONDONTWRITEBYTECODE: "1",
      PYTHONPATH: "",
    });
  });

  test("the list names every variable that a fixture file reads and that is no GT_ variable", () => {
    const names = new Set<string>();
    const pattern = /(?:environ\.get\(|environ\[|getenv\()\s*["']([A-Za-z_][A-Za-z0-9_]*)["']/g;
    for (const file of new Bun.Glob("**/*.py").scanSync({
      cwd: join(import.meta.dir, "../../crates/integration-tests/fixtures"),
      absolute: true,
    })) {
      for (const match of readFileSync(file, "utf8").matchAll(pattern)) names.add(match[1]);
    }
    expect(names.size).toBeGreaterThan(5);
    const undecided = [...names].filter(
      (name) => !name.startsWith("GT_") && !driver.FIXTURE_ENVIRONMENT_NAMES.includes(name),
    );
    expect(undecided).toEqual([]);
  });
});

describe("gitEnv", () => {
  test("drops GIT_DIR and GIT_WORK_TREE and keeps the rest", () => {
    expect(driver.gitEnv({ GIT_DIR: "/a", GIT_WORK_TREE: "/b", PATH: "/bin" })).toEqual({ ...configlessGit, PATH: "/bin" });
  });

  test("drops each variable that selects a repository or an index", () => {
    const host = {
      GIT_DIR: "/a",
      GIT_WORK_TREE: "/b",
      GIT_INDEX_FILE: "/c",
      GIT_OBJECT_DIRECTORY: "/d",
      GIT_ALTERNATE_OBJECT_DIRECTORIES: "/e",
      GIT_COMMON_DIR: "/f",
      GIT_NAMESPACE: "ns",
      GIT_PREFIX: "sub/",
      PATH: "/bin",
    };
    expect(driver.gitEnv(host)).toEqual({ ...configlessGit, PATH: "/bin" });
  });

  test("drops each other GIT_* variable that can change a result", () => {
    const host = {
      GIT_TEMPLATE_DIR: "/tpl",
      GIT_DEFAULT_HASH: "sha256",
      GIT_AUTHOR_NAME: "host",
      GIT_TERMINAL_PROMPT: "0",
      PATH: "/bin",
    };
    expect(driver.gitEnv(host)).toEqual({ ...configlessGit, PATH: "/bin" });
  });

  test("drops each variable that injects or locates git configuration", () => {
    const host = {
      GIT_CONFIG_COUNT: "1",
      GIT_CONFIG_KEY_0: "core.excludesFile",
      GIT_CONFIG_VALUE_0: "/x",
      GIT_CONFIG_PARAMETERS: "'core.hooksPath=/h'",
      GIT_CONFIG_SYSTEM: "/s",
      GIT_CONFIG_GLOBAL: "/g",
      HOME: "/h",
      XDG_CONFIG_HOME: "/xdg",
      PATH: "/bin",
    };
    expect(driver.gitEnv(host)).toEqual({ ...configlessGit, PATH: "/bin" });
  });
});

describe("childEnv: GT_ variables", () => {
  test("removes the host GT_* variables that the fixture reads", () => {
    const env = driver.childEnv({ PATH: "/bin", GT_BACKEND: "nope", GT_DATA_DIR: "/d" });
    expect(Object.keys(env).sort()).toEqual(["PATH", "PYTHONDONTWRITEBYTECODE", "PYTHONPATH"]);
  });
});

describe("loadMutations: config-change", () => {
  test("rejects config-change as a gap marker, because soll has the config edge", () => {
    const dir = tempDir();
    const path = join(dir, "mutations.json");
    writeFileSync(
      path,
      JSON.stringify([
        { id: "c", file: "pyproject.toml", kind: "break-return", find: "a", replace: "b", pattern: 39, gap: "config-change" },
      ]),
    );
    expect(() => driver.loadMutations(path)).toThrow(/unknown gap marker config-change/);
  });
});

describe("listTestFiles: python_files with a path", () => {
  function repoWith(glob: string): string {
    const repo = tempDir();
    writeTree(repo, {
      "pyproject.toml": `[tool.pytest.ini_options]\npython_files = ["${glob}"]\n`,
      "tests/unit/check_a.py": "",
      "tests/unit/deep/check_d.py": "",
      "tests/other/check_b.py": "",
      "tests/test_c.py": "",
    });
    return repo;
  }

  test("matches the glob against the end of the path", () => {
    expect(driver.listTestFiles(repoWith("unit/check_*.py"))).toEqual(["tests/unit/check_a.py"]);
  });

  test("matches a glob that starts at the test root", () => {
    expect(driver.listTestFiles(repoWith("tests/unit/check_?.py"))).toEqual(["tests/unit/check_a.py"]);
  });

  test("lets * cross a path separator, as fnmatch does", () => {
    expect(driver.listTestFiles(repoWith("tests/*/check_*.py"))).toEqual([
      "tests/other/check_b.py",
      "tests/unit/check_a.py",
      "tests/unit/deep/check_d.py",
    ]);
  });
});

const nestedRun: driver.RunSpec = {
  id: "nested",
  cwd: ".",
  rootdir: "nested",
  args: ["-c", "nested/pytest.ini", "nested/tests"],
};

describe("sessionCommand", () => {
  test("installs only pytest and the pins of the run, as no editable project", () => {
    const cmd = driver.sessionCommand("/x.xml", { ...nestedRun, with: ["pytest-mypy==1.1.0"] });
    expect(cmd).toContain("--no-project");
    expect(cmd[cmd.indexOf("pytest-mypy==1.1.0") - 1]).toBe("--with");
    expect(cmd[cmd.indexOf("pytest==8.4.2") - 1]).toBe("--with");
    expect(cmd).not.toContain("--with-editable");
    expect(cmd).not.toContain(driver.PYTEST_MOCK_PIN);
  });

  test("puts the arguments of the run after the pytest options", () => {
    const cmd = driver.sessionCommand("/x.xml", nestedRun);
    expect(cmd.slice(-3)).toEqual(["-c", "nested/pytest.ini", "nested/tests"]);
    expect(cmd).toContain("--junitxml=/x.xml");
    expect(cmd).toContain("--continue-on-collection-errors");
  });
});

describe("listRunFiles", () => {
  const tree = {
    "nested/tests/chk_a.py": "",
    "nested/tests/test_b.py": "",
    "nested/lib/helper.py": "",
    "other/test_c.py": "",
  };

  test("lists the default globs below the rootdir, relative to the rootdir", () => {
    const repo = tempDir();
    writeTree(repo, tree);
    expect(driver.listRunFiles(repo, nestedRun)).toEqual(["tests/test_b.py"]);
  });

  test("lists the globs of the run", () => {
    const repo = tempDir();
    writeTree(repo, tree);
    expect(driver.listRunFiles(repo, { ...nestedRun, candidates: ["chk_*.py"] })).toEqual([
      "tests/chk_a.py",
    ]);
    expect(driver.listRunFiles(repo, { ...nestedRun, candidates: ["*.py"] })).toEqual([
      "lib/helper.py",
      "tests/chk_a.py",
      "tests/test_b.py",
    ]);
  });

  test("a rootdir of a dot lists the whole repository", () => {
    const repo = tempDir();
    writeTree(repo, tree);
    expect(driver.listRunFiles(repo, { ...nestedRun, rootdir: "." })).toEqual([
      "nested/tests/test_b.py",
      "other/test_c.py",
    ]);
  });
});

describe("prefixResult", () => {
  const result: MutationResult = {
    outcome: "failed",
    failing_test_files: ["tests/a.py"],
    skipped_test_files: ["tests/b.py"],
    run: "nested",
  };

  test("puts the rootdir before each file", () => {
    expect(driver.prefixResult(result, "nested")).toEqual({
      outcome: "failed",
      failing_test_files: ["nested/tests/a.py"],
      skipped_test_files: ["nested/tests/b.py"],
      run: "nested",
    });
  });

  test("a rootdir of a dot changes nothing", () => {
    expect(driver.prefixResult(result, ".")).toEqual(result);
  });
});

describe("prepareRun: a run spec", () => {
  test("copies, mutates and lists the files of the run without the oversized module", () => {
    const source = tempDir();
    writeTree(source, { "nested/tests/test_a.py": "x = 1\n" });
    const m = {
      id: "e",
      file: "nested/tests/test_a.py",
      kind: "break-return",
      find: "x = 1",
      replace: "x = 2",
      pattern: 1,
    } as Mutation;
    const root = join(tempDir(), "repo");
    expect(driver.prepareRun(source, root, m, nestedRun)).toEqual(["tests/test_a.py"]);
    expect(readFileSync(join(root, "nested/tests/test_a.py"), "utf8")).toBe("x = 2\n");
  });
});

describe("loadRuns", () => {
  function loadRuns(list: unknown[]): driver.RunSpec[] {
    const path = join(tempDir(), "runs.json");
    writeFileSync(path, JSON.stringify(list));
    return driver.loadRuns(path);
  }

  test("accepts a run with the optional fields", () => {
    const list = loadRuns([{ ...nestedRun, candidates: ["*.py"], with: ["x==1"] }]);
    expect(list[0].with).toEqual(["x==1"]);
  });

  test("rejects a run without an id", () => {
    expect(() => loadRuns([{ ...nestedRun, id: "" }])).toThrow(/bad field id/);
  });

  test("rejects arguments that are not a list of strings", () => {
    expect(() => loadRuns([{ ...nestedRun, args: "-q" }])).toThrow(/args must be a list of strings/);
  });

  test("rejects a duplicate id", () => {
    expect(() => loadRuns([nestedRun, nestedRun])).toThrow(/duplicate run id: nested/);
  });
});

describe("loadMutations: run", () => {
  const path = () => join(tempDir(), "mutations.json");
  const entry = { id: "e", file: "a.py", kind: "break-return", find: "x", replace: "y", pattern: 3 };

  test("keeps the run of a mutation", () => {
    const p = path();
    writeFileSync(p, JSON.stringify([{ ...entry, run: "nested" }]));
    expect(driver.loadMutations(p)[0].run).toBe("nested");
  });

  test("rejects an empty run", () => {
    const p = path();
    writeFileSync(p, JSON.stringify([{ ...entry, run: "" }]));
    expect(() => driver.loadMutations(p)).toThrow(/bad field run/);
  });
});

describe("classifyRun: run", () => {
  test("a result carries the run of its mutation", () => {
    const m = { id: "e", file: "a.py", kind: "k", pattern: 1, run: "nested" } as Mutation;
    const report = driver.classifyRun(m, run({ exitCode: 0, xml: junit([passed("tests.test_a")]) }), [
      "tests/test_a.py",
    ]);
    expect(report.result.run).toBe("nested");
  });
});

describe("diffExpected: runs", () => {
  const base = {
    pytest: "8.4.2",
    python: "3.12",
    baseline_test_files: ["a/tests/test_a.py"],
    runs: { a: ["a/tests/test_a.py"] },
    mutations: {},
  } as Expected;

  test("reports a changed baseline of one run", () => {
    const changed = { ...base, runs: { a: [] } } as Expected;
    expect(driver.diffExpected(base, changed, false).join("\n")).toMatch(/baseline of run a differs/);
  });

  test("equal runs give no difference", () => {
    expect(driver.diffExpected(base, { ...base }, false)).toEqual([]);
  });
});

describe("FIXTURES", () => {
  test("lists the main, config and global corpora in this order", () => {
    expect(driver.FIXTURES.map((f) => f.name)).toEqual([
      "python-ground-truth",
      "python-ground-truth-config",
      "python-ground-truth-global",
    ]);
  });

  test("gives the global corpus a runs file", () => {
    const global = driver.FIXTURES[2];
    expect(global.runsPath).toBe(join(dirname(global.repo), "runs.json"));
    expect(existsSync(global.runsPath as string)).toBe(true);
  });

  test("keeps each mutation id unique across the corpora", () => {
    const ids = driver.FIXTURES.flatMap((f) => driver.loadMutations(f.mutationsPath).map((m) => m.id));
    expect(new Set(ids).size).toBe(ids.length);
  });

  test("names a known run for each mutation of the global corpus", () => {
    const global = driver.FIXTURES[2];
    const runs = driver.loadRuns(global.runsPath as string).map((r) => r.id);
    for (const m of driver.loadMutations(global.mutationsPath)) expect(runs).toContain(m.run as string);
  });
});

describe("main corpus: patterns that give runAll for the whole project", () => {
  const repo = driver.FIXTURES[0].repo;
  const files = (readdirSync(repo, { recursive: true }) as string[]).filter(
    (rel) => existsSync(join(repo, rel)) && statSync(join(repo, rel)).isFile(),
  );

  test("has no argument file in addopts", () => {
    const config = readFileSync(join(repo, "pyproject.toml"), "utf8");
    expect(config).not.toMatch(/addopts\s*=.*@\S/);
  });

  test("has no setup.py with a pytest11 entry point", () => {
    for (const rel of files.filter((f) => f.endsWith("setup.py")))
      expect(readFileSync(join(repo, rel), "utf8")).not.toContain("pytest11");
  });

  test("defines no hook that runs after the deselection", () => {
    const hook =
      /def (pytest_collection_modifyitems|pytest_collection_finish|pytest_runtestloop|pytest_deselected|pytest_report_collectionfinish|pytest_collection)\b/;
    const definers = files.filter(
      (rel) => rel.endsWith(".py") && hook.test(readFileSync(join(repo, rel), "utf8")),
    );
    expect(definers).toEqual([]);
  });
});

describe("global corpus", () => {
  const repo = driver.FIXTURES[2].repo;

  test("has an argument file in addopts", () => {
    expect(readFileSync(join(repo, "pyproject.toml"), "utf8")).toMatch(/addopts\s*=.*@opts\.txt/);
  });

  test("has a setup.py with a pytest11 entry point", () => {
    expect(readFileSync(join(repo, "setuppy_plug/setup.py"), "utf8")).toContain("pytest11");
  });

  test("has a collection hook in a conftest with a test file and in one without", () => {
    for (const dir of ["tests/hook_tests", "tests/hooks_only"])
      expect(readFileSync(join(repo, dir, "conftest.py"), "utf8")).toContain(
        "def pytest_collection_modifyitems",
      );
  });
});

describe("sessionCommand: editable projects", () => {
  test("installs each editable project of the run", () => {
    const cmd = driver.sessionCommand("x.xml", { ...nestedRun, editable: ["./setuppy_plug"] });
    expect(cmd[cmd.indexOf("./setuppy_plug") - 1]).toBe("--with-editable");
  });
});

describe("loadRuns: editable", () => {
  function loadRuns(list: unknown[]): driver.RunSpec[] {
    const path = join(tempDir(), "runs.json");
    writeFileSync(path, JSON.stringify(list));
    return driver.loadRuns(path);
  }

  test("accepts a list of editable projects", () => {
    expect(loadRuns([{ ...nestedRun, editable: ["./p"] }])[0].editable).toEqual(["./p"]);
  });

  test("rejects editable projects that are not a list of strings", () => {
    expect(() => loadRuns([{ ...nestedRun, editable: "./p" }])).toThrow(
      /editable must be a list of strings/,
    );
  });
});

describe("main corpus: tainted conftest", () => {
  const main = driver.FIXTURES[0];
  const global = driver.FIXTURES[2];

  function conftests(repo: string): string[] {
    return (readdirSync(repo, { recursive: true }) as string[]).filter((rel) => rel.endsWith("conftest.py"));
  }

  test("has no conftest that reads the environment", () => {
    const readers = conftests(main.repo).filter((rel) =>
      /environ|getenv/.test(readFileSync(join(main.repo, rel), "utf8")),
    );
    expect(readers).toEqual([]);
  });

  test("moved the sys.path edit and the unresolved read to the global corpus", () => {
    for (const dir of ["tests/syspath_tests", "tests/cfgread_tests"]) {
      expect(existsSync(join(main.repo, dir))).toBe(false);
      expect(readFileSync(join(global.repo, dir, "conftest.py"), "utf8")).toMatch(/environ/);
    }
  });

  test("moved the files that the two patterns read", () => {
    for (const rel of ["extra/extra_mod.py", "data/c.json"]) {
      expect(existsSync(join(main.repo, rel))).toBe(false);
      expect(existsSync(join(global.repo, rel))).toBe(true);
    }
  });

  test("runs the mutations of patterns 63 and 64 in the global session", () => {
    const moved = driver.loadMutations(global.mutationsPath).filter((m) => [63, 64].includes(m.pattern));
    expect(moved.map((m) => m.id).sort()).toEqual(["corrupt-data-c", "raise-extra-extra-mod"]);
    for (const m of moved) expect(m.run).toBe("global");
    const inMain = driver.loadMutations(main.mutationsPath).filter((m) => [63, 64].includes(m.pattern));
    expect(inMain).toEqual([]);
  });

  test("keeps no result of the moved mutations in the main expected.json", () => {
    const expected = JSON.parse(readFileSync(main.expectedPath, "utf8")) as Expected;
    expect(Object.keys(expected.mutations)).not.toContain("corrupt-data-c");
    expect(Object.keys(expected.mutations)).not.toContain("raise-extra-extra-mod");
  });
});

describe("fixture bytecode", () => {
  const root = join(dirname(driver.FIXTURES[0].repo), "..");

  test("tracks no bytecode below the fixtures", () => {
    const run = Bun.spawnSync(["git", "ls-files", "."], { cwd: root });
    const tracked = run.stdout.toString().split("\n");
    expect(tracked.filter((path) => /__pycache__|\.pyc$/.test(path))).toEqual([]);
  });

  test("ignores bytecode below each fixture repository", () => {
    for (const fixture of driver.FIXTURES) {
      const path = join(fixture.repo, "pkg/__pycache__/mod.cpython-312.pyc");
      expect(Bun.spawnSync(["git", "check-ignore", "-q", path], { cwd: root }).exitCode).toBe(0);
    }
  });
});

describe("config corpus: mypy status item on a test file", () => {
  const config = driver.FIXTURES[1];
  const project = join(config.repo, "typed_status");
  const mutations = driver.loadMutations(config.mutationsPath).filter((m) => m.pattern === 83);
  const expected = JSON.parse(readFileSync(config.expectedPath, "utf8")) as Expected;

  test("has a session with the pins of the checker-flag session", () => {
    const runs = driver.loadRuns(config.runsPath as string);
    const status = runs.find((r) => r.id === "checker-status");
    const flag = runs.find((r) => r.id === "checker-flag");
    expect(status?.cwd).toBe("typed_status");
    expect(status?.with).toEqual(flag?.with);
  });

  test("collects the test directory first, so the status item lands on a test file", () => {
    const ini = readFileSync(join(project, "pytest.ini"), "utf8");
    expect(ini).toMatch(/addopts\s*=\s*--mypy/);
    expect(ini).toMatch(/testpaths\s*=\s*tests\s*$/m);
  });

  test("has no module file that shares a name with a standard library module", () => {
    const files = (readdirSync(project, { recursive: true }) as string[]).filter((rel) => rel.endsWith(".py"));
    const names = files.map((rel) => rel.split("/").pop());
    expect(names.filter((name) => ["types.py", "typing.py", "enum.py"].includes(name as string))).toEqual([]);
  });

  test("names no module of the typed_proj project, so the import resolver finds one candidate", () => {
    const modules = readdirSync(project).filter((name) => statSync(join(project, name)).isDirectory());
    const other = readdirSync(join(config.repo, "typed_proj"));
    expect(modules.filter((name) => other.includes(name))).toEqual(["tests"]);
  });

  test("imports the module that only mypy sees under TYPE_CHECKING", () => {
    const service = readFileSync(join(project, "status_app/service.py"), "utf8");
    expect(service).toMatch(/if TYPE_CHECKING:\n\s+from status_only\.shapes import Thing/);
    expect(readFileSync(join(project, "tests/test_status.py"), "utf8")).not.toContain("status_only");
  });

  test("mutates only the module that only mypy sees, with no gap marker", () => {
    expect(mutations.length).toBeGreaterThanOrEqual(2);
    for (const m of mutations) {
      expect(m.run).toBe("checker-status");
      expect(m.file).toBe("typed_status/status_only/shapes.py");
      expect(m.gap).toBeUndefined();
    }
  });

  test("records a failure of only the status item on the test file", () => {
    const failing = mutations.filter((m) => m.expect !== "no-failure");
    expect(failing.length).toBeGreaterThanOrEqual(1);
    for (const m of failing)
      expect(expected.mutations[m.id].failing_test_files).toEqual(["typed_status/tests/test_status.py"]);
  });

  test("records a control that fails nothing", () => {
    const controls = mutations.filter((m) => m.expect === "no-failure");
    expect(controls.length).toBe(1);
    expect(expected.mutations[controls[0].id].failing_test_files).toEqual([]);
  });
});
