#!/usr/bin/env bun
/**
 * Builds the pytest ground truth for public Python repositories: the test
 * files that fail in a full pytest run when one source file breaks.
 *
 * Usage:
 *   bun scripts/python-oss-ground-truth.ts --repo flask --write
 *   bun scripts/python-oss-ground-truth.ts --repo httpx --write
 *   bun scripts/python-oss-ground-truth.ts --repo flask --rerun 5 --seed 1
 *
 * Options:
 *   --repo <flask|httpx>   repository to measure (required)
 *   --write                clone, run baseline twice, run all mutations, write the JSON file
 *   --rerun <n>            rerun n random mutations from the JSON file and compare
 *   --seed <n>             seed for the random pick of --rerun (default 1)
 *   --jobs <n>             parallel pytest runs (default 2; 1 for httpx, which tests a fixed port)
 *   --budget-minutes <n>   stop starting mutations after n minutes (default 60)
 *   --work <dir>           reuse this work directory (default: a new temporary directory)
 *
 * Requires git and uv on PATH. The repositories are cloned from GitHub.
 */

import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve, sep } from "node:path";

const FIXTURE_DIR = resolve(
  import.meta.dir,
  "../crates/integration-tests/fixtures/python-oss-ground-truth",
);
const MUTATION_MARK = 'raise RuntimeError("soll-mutation")';
const BAD_DATA_LINE = "{% soll-mutation %}\n";
const PYTEST_TIMEOUT_MS = 30 * 60 * 1000;
const PYTHON_VERSION = "3.12";
const PLUGIN_NAME = "soll_ground_truth";
const UTF8_BOM = Buffer.from([0xef, 0xbb, 0xbf]);
const FULL_SHA = /^[0-9a-f]{40}$/;
const TEST_MODULE = /^(test_.*|.*_test)\.py$/;

export interface RepoConfig {
  url: string;
  sha: string;
  pkgDir: string;
  pythonPath: string;
  testDirs: string[];
  extras: string[];
  serialOnly: boolean;
  lockedGroups?: string[];
  requirementsFile?: string;
  requirementNames?: string[];
}

export const REPOS: Record<string, RepoConfig> = {
  flask: {
    url: "https://github.com/pallets/flask.git",
    sha: "49943b5a94413a530761350f04e896f76e8d620e",
    pkgDir: "src/flask",
    pythonPath: "src",
    testDirs: ["tests"],
    extras: [],
    serialOnly: false,
    lockedGroups: ["tests"],
  },
  httpx: {
    url: "https://github.com/encode/httpx.git",
    sha: "e347fb5e93b91f7cf63a575f595f33db8d90fe20",
    pkgDir: "httpx",
    pythonPath: ".",
    testDirs: ["tests"],
    extras: ["brotli", "cli", "http2", "socks", "zstd"],
    serialOnly: true,
    requirementsFile: "requirements.txt",
    requirementNames: ["chardet", "cryptography", "pytest", "trio", "trustme", "uvicorn"],
  },
};

export type Kind = "raise-at-import" | "break-function" | "corrupt-data";
export type Outcome = "failed" | "startup-failure" | "timeout" | "error" | "no-failure";
export type RunStatus = "ran" | "startup-failure" | "timeout" | "error";

export interface Mutation {
  id: string;
  file: string;
  kind: Kind;
  line?: number;
  endLine?: number;
  indent?: string;
}

export interface MutationResult {
  id: string;
  file: string;
  kind: Kind;
  outcome: Outcome;
  failing_test_files: string[];
  error?: string;
}

export interface RawResult {
  id: string;
  file: string;
  kind: Kind;
  status: RunStatus;
  badIds: string[];
  unseenFiles: string[];
  error?: string;
}

export interface RunSummary {
  exit_code: number;
  tests: number;
  failures: number;
  errors: number;
  skipped: number;
  failing_files: string[];
}

export interface Case {
  id: string;
  bad: boolean;
}

export interface Report {
  cases: Case[];
  tests: number;
  failures: number;
  errors: number;
  skipped: number;
}

export interface Args {
  repo: string;
  write: boolean;
  rerun: number;
  seed: number;
  jobs: number;
  budgetMinutes: number;
  work: string | null;
}

export function parseArgs(argv: string[]): Args {
  const args: Args = {
    repo: "",
    write: false,
    rerun: 0,
    seed: 1,
    jobs: 0,
    budgetMinutes: 60,
    work: null,
  };
  let jobs: number | null = null;
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--repo") args.repo = argv[++i];
    else if (a === "--write") args.write = true;
    else if (a === "--rerun") args.rerun = Number(argv[++i]);
    else if (a === "--seed") args.seed = Number(argv[++i]);
    else if (a === "--jobs") jobs = Math.max(1, Number(argv[++i]));
    else if (a === "--budget-minutes") args.budgetMinutes = Number(argv[++i]);
    else if (a === "--work") args.work = resolve(argv[++i]);
    else throw new Error("unknown argument: " + a);
  }
  const cfg = REPOS[args.repo];
  if (!cfg) throw new Error("pass --repo with one of: " + Object.keys(REPOS).join(", "));
  if (args.write === args.rerun > 0) throw new Error("pass exactly one of --write or --rerun <n>");
  if (jobs !== null && jobs > 1 && cfg.serialOnly)
    throw new Error(args.repo + " tests use a fixed port: pass --jobs 1");
  args.jobs = jobs ?? (cfg.serialOnly ? 1 : 2);
  return args;
}

/** Run a command and return its standard output. Throws with both output streams on a non-zero exit. */
export function sh(cmd: string[], cwd?: string, env?: Record<string, string>): string {
  const p = Bun.spawnSync(cmd, { cwd, env: { ...process.env, ...env } });
  if (p.exitCode !== 0)
    throw new Error(
      "command failed (" +
        p.exitCode +
        "): " +
        cmd.join(" ") +
        "\n" +
        p.stdout.toString() +
        p.stderr.toString(),
    );
  return p.stdout.toString();
}

/** Return every file under `root` as sorted POSIX paths relative to `root`. */
export function walk(root: string): string[] {
  const out: string[] = [];
  for (const rel of readdirSync(root, { recursive: true, withFileTypes: true })) {
    if (!rel.isFile()) continue;
    const full = join(rel.parentPath, rel.name);
    const posix = full
      .slice(root.length + 1)
      .split("\\")
      .join("/");
    if (posix.split("/").some((p) => p === "__pycache__" || p === ".git")) continue;
    out.push(posix);
  }
  return out.sort();
}

const ANALYZE_PY = String.raw`
import ast, json, re, sys
src = open(sys.argv[1], "rb").read()
tree = ast.parse(src)
lines = src.split(b"\n")
cookie = re.compile(rb"^[ \t\f\r]*#.*?coding[:=][ \t]*[-\w.]+")
skippable = re.compile(rb"^[ \t\f\r]*(#.*)?$")
last = 0
head = [line.removeprefix(b"\xef\xbb\xbf") if n == 0 else line for n, line in enumerate(lines[:2])]
for number, line in enumerate(head, 1):
    if cookie.match(line):
        last = number
        break
    if not skippable.match(line):
        break
body = tree.body
i = 0
if body and isinstance(body[0], ast.Expr) and isinstance(getattr(body[0], "value", None), ast.Constant) and isinstance(body[0].value.value, str):
    last = body[0].end_lineno
    i = 1
while i < len(body) and isinstance(body[i], ast.ImportFrom) and body[i].module == "__future__":
    last = body[i].end_lineno
    i += 1
funcs = []
for node in body:
    if not isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
        continue
    decos = [ast.unparse(d) for d in node.decorator_list]
    if any(d == "overload" or d.endswith(".overload") for d in decos):
        continue
    first = node.body[0]
    text = lines[first.lineno - 1]
    if first.lineno == node.lineno or text[: first.col_offset].strip() != b"":
        continue
    funcs.append({"name": node.name, "line": first.lineno, "endLine": node.end_lineno, "indent": text[: first.col_offset].decode("ascii")})
print(json.dumps({"insertAfter": last, "functions": funcs}))
`;

const PLUGIN_PY = String.raw`
import json

CASES = {}


def pytest_addoption(parser):
    parser.addoption("--soll-ground-truth-out", default=None)


def record(nodeid, failed):
    CASES[nodeid] = CASES.get(nodeid, False) or failed


def pytest_runtest_logreport(report):
    record(report.nodeid, report.failed)


def pytest_collectreport(report):
    if report.failed or report.skipped:
        record(report.nodeid, report.failed)


def pytest_sessionfinish(session):
    with open(session.config.getoption("--soll-ground-truth-out"), "w") as out:
        json.dump([{"id": nodeid, "bad": bad} for nodeid, bad in CASES.items()], out)
`;

/** Parse one Python file with the host Python and return the insert point and module-level functions. */
export function analyze(path: string): {
  insertAfter: number;
  functions: { name: string; line: number; endLine: number; indent: string }[];
} {
  return JSON.parse(sh(["python3", "-I", "-c", ANALYZE_PY, path]));
}

/** List every mutation for the clean tree, in a fixed order. */
export function listMutations(root: string, cfg: RepoConfig): Mutation[] {
  const all = walk(root);
  const inTestDir = (f: string) => cfg.testDirs.some((d) => f.startsWith(d + "/"));
  const out: Mutation[] = [];
  const pkgFiles = all.filter((f) => f.startsWith(cfg.pkgDir + "/") && f.endsWith(".py"));
  const supportFiles = all.filter(
    (f) => f.endsWith(".py") && inTestDir(f) && !TEST_MODULE.test(basename(f)),
  );
  const conftests = all.filter((f) => basename(f) === "conftest.py");
  for (const f of pkgFiles)
    out.push({ id: "raise-at-import:" + f, file: f, kind: "raise-at-import" });
  for (const f of [...new Set([...conftests, ...supportFiles])].sort()) {
    out.push({ id: "raise-at-import:" + f, file: f, kind: "raise-at-import" });
  }
  for (const f of pkgFiles) {
    const seen = new Map<string, number>();
    for (const fn of analyze(join(root, f)).functions.slice(0, 3)) {
      const n = (seen.get(fn.name) ?? 0) + 1;
      seen.set(fn.name, n);
      const name = n > 1 ? fn.name + "@" + fn.line : fn.name;
      out.push({
        id: "break-function:" + f + "::" + name,
        file: f,
        kind: "break-function",
        line: fn.line,
        endLine: fn.endLine,
        indent: fn.indent,
      });
    }
  }
  const testSources = all
    .filter((f) => inTestDir(f) && f.endsWith(".py"))
    .map((f) => readFileSync(join(root, f), "utf8"))
    .join("\n");
  for (const f of all) {
    if (!inTestDir(f) || f.endsWith(".py") || f.endsWith(".pyc")) continue;
    if (testSources.includes(basename(f)))
      out.push({ id: "corrupt-data:" + f, file: f, kind: "corrupt-data" });
  }
  return out;
}

/** Apply one mutation in place in a copy of the clean tree. Works on bytes so a byte order mark and a coding cookie stay intact. */
export function applyMutation(root: string, m: Mutation, insertAfter: number): void {
  const path = join(root, m.file);
  if (m.kind === "corrupt-data") {
    writeFileSync(path, BAD_DATA_LINE);
    return;
  }
  const bytes = readFileSync(path);
  const bom = bytes.subarray(0, UTF8_BOM.length).equals(UTF8_BOM) ? UTF8_BOM : Buffer.alloc(0);
  const lines = bytes.subarray(bom.length).toString("latin1").split("\n");
  if (m.kind === "raise-at-import") {
    lines.splice(insertAfter, 0, MUTATION_MARK);
  } else {
    lines.splice(m.line! - 1, m.endLine! - m.line! + 1, m.indent + MUTATION_MARK);
  }
  writeFileSync(path, Buffer.concat([bom, Buffer.from(lines.join("\n"), "latin1")]));
}

function xmlDecode(s: string): string {
  return s
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");
}

/** Read the test, failure, error and skip counts from the root of a junit XML report. */
export function parseJunitCounts(xml: string): Omit<Report, "cases"> {
  const suite = xml.match(/<testsuite\b([^>]*)>/)?.[1] ?? "";
  const num = (k: string) =>
    Number(xmlDecode(suite).match(new RegExp("\\b" + k + '="(\\d+)"'))?.[1] ?? 0);
  return {
    tests: num("tests"),
    failures: num("failures"),
    errors: num("errors"),
    skipped: num("skipped"),
  };
}

/** Return the file part of a pytest node id. */
export function fileOf(id: string): string {
  return id.split("::")[0];
}

function mapCase(id: string, testFiles: string[]): string[] | null {
  const path = fileOf(id);
  if (testFiles.includes(path)) return [path];
  const under = testFiles.filter((f) => f.startsWith(path + "/"));
  return under.length > 0 && !path.endsWith(".py") ? under : null;
}

/**
 * Map a node id to test files. A test or a failed module maps to its file.
 * A failed directory maps to every known test file below it. Other ids map to every file.
 */
export function casePaths(id: string, testFiles: string[]): string[] {
  const mapped = mapCase(id, testFiles);
  if (mapped) return mapped;
  console.error("warning: cannot map node id " + id + "; counting all test files");
  return [...testFiles];
}

export interface Env {
  root: string;
  cfg: RepoConfig;
  venv: string;
  clean: string;
  timeoutMs: number;
}

export interface RawRun {
  exitCode: number;
  report: Report | null;
  log: string;
  timedOut: boolean;
}

/** Write the pytest plugin that records node ids and return its directory. */
export function ensurePlugin(root: string): string {
  const dir = join(root, "plugin");
  const path = join(dir, PLUGIN_NAME + ".py");
  if (!existsSync(path)) {
    mkdirSync(dir, { recursive: true });
    writeFileSync(path, PLUGIN_PY);
  }
  return dir;
}

/** Build the environment of a pytest run from scratch, so the host variables cannot change a result. */
export function pytestEnv(env: Env, tree: string, pluginDir: string): Record<string, string> {
  const home = join(env.root, "home");
  mkdirSync(home, { recursive: true });
  return {
    PATH: join(env.venv, "bin") + ":/usr/bin:/bin",
    HOME: home,
    PYTHONDONTWRITEBYTECODE: "1",
    PYTEST_ADDOPTS: "",
    PYTHONPATH: [resolve(tree, env.cfg.pythonPath), pluginDir].join(":"),
  };
}

const activeGroups = new Set<number>();

function killGroup(pid: number): void {
  try {
    process.kill(-pid, "SIGKILL");
  } catch (e) {
    const code = (e as NodeJS.ErrnoException).code;
    if (code !== "ESRCH" && code !== "EPERM") throw e;
  }
}

process.on("exit", () => {
  for (const pid of activeGroups) killGroup(pid);
});

/**
 * The command line of one pytest run. The marker expression skips tests that the repository marks as network.
 * Such a test can connect to an address that does not answer.
 */
export function pytestArguments(venv: string, junitPath: string, casesPath: string): string[] {
  return [
    join(venv, "bin/python"),
    "-m",
    "pytest",
    "-q",
    "-m",
    "not network",
    "-p",
    "no:cacheprovider",
    "-p",
    PLUGIN_NAME,
    "--soll-ground-truth-out=" + casesPath,
    "--continue-on-collection-errors",
    "-o",
    "junit_family=xunit1",
    "--junitxml=" + junitPath,
  ];
}

/**
 * Run the full suite in a tree in its own process group. The tree comes first on PYTHONPATH, so it wins over the editable install.
 * At the timeout the whole group is killed, so child servers do not keep their ports.
 */
export async function runPytest(env: Env, tree: string, tag: string): Promise<RawRun> {
  const runs = join(env.root, "runs");
  const junitPath = join(runs, tag + ".junit.xml");
  const casesPath = join(runs, tag + ".cases.json");
  mkdirSync(runs, { recursive: true });
  rmSync(junitPath, { force: true });
  rmSync(casesPath, { force: true });
  const proc = Bun.spawn(pytestArguments(env.venv, junitPath, casesPath), {
    cwd: tree,
    env: pytestEnv(env, tree, ensurePlugin(env.root)),
    stdout: "pipe",
    stderr: "pipe",
    detached: true,
  });
  activeGroups.add(proc.pid);
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    killGroup(proc.pid);
  }, env.timeoutMs);
  try {
    const [out, err] = await Promise.all([
      new Response(proc.stdout).text(),
      new Response(proc.stderr).text(),
    ]);
    const exitCode = await proc.exited;
    const counts = existsSync(junitPath)
      ? parseJunitCounts(readFileSync(junitPath, "utf8"))
      : { tests: 0, failures: 0, errors: 0, skipped: 0 };
    const report =
      !timedOut && existsSync(casesPath)
        ? { cases: JSON.parse(readFileSync(casesPath, "utf8")) as Case[], ...counts }
        : null;
    return { exitCode, report, log: out + err, timedOut };
  } finally {
    clearTimeout(timer);
    killGroup(proc.pid);
    activeGroups.delete(proc.pid);
    rmSync(junitPath, { force: true });
    rmSync(casesPath, { force: true });
  }
}

export function copyTree(env: Env, tag: string): string {
  const dest = join(env.root, "copies", tag);
  rmSync(dest, { recursive: true, force: true });
  cpSync(env.clean, dest, { recursive: true, filter: (src) => basename(src) !== ".git" });
  return dest;
}

/** Clone into `<root>/clean` if missing, then move to `pinnedSha`. Rejects anything but a full sha, so no download floats. */
export function prepareClone(
  root: string,
  url: string,
  pinnedSha: string,
): { clean: string; sha: string } {
  if (!FULL_SHA.test(pinnedSha ?? ""))
    throw new Error("a full commit sha is required to pin the clone, got: " + pinnedSha);
  const clean = join(root, "clean");
  if (!existsSync(clean)) sh(["git", "clone", "-q", url, clean]);
  sh(["git", "checkout", "-q", pinnedSha], clean);
  const sha = sh(["git", "rev-parse", "HEAD"], clean).trim();
  if (sha !== pinnedSha)
    throw new Error("sha mismatch: work directory at " + sha + ", stored result at " + pinnedSha);
  return { clean, sha };
}

export interface InstallStep {
  cmd: string[];
  cwd?: string;
  env?: Record<string, string>;
}

/** List the install commands for a repository. A lock file wins over loose requirements. A constraints file pins the other packages. */
export function installSteps(
  cfg: RepoConfig,
  clean: string,
  venv: string,
  constraintsFile?: string,
): InstallStep[] {
  if (cfg.lockedGroups) {
    const groups = cfg.lockedGroups.flatMap((g) => ["--group", g]);
    return [
      {
        cmd: [
          "uv",
          "sync",
          "--locked",
          "--no-default-groups",
          ...groups,
          "--python",
          PYTHON_VERSION,
        ],
        cwd: clean,
        env: { UV_PROJECT_ENVIRONMENT: venv },
      },
    ];
  }
  const specs: string[] = [];
  if (cfg.requirementsFile) {
    const names = new Set(cfg.requirementNames);
    for (const line of readFileSync(join(clean, cfg.requirementsFile), "utf8").split("\n")) {
      const m = line.match(/^([A-Za-z0-9_.-]+)(?:\[[^\]]*\])?==/);
      if (m && names.has(m[1].toLowerCase())) specs.push(line.trim());
    }
  }
  const project = cfg.extras.length > 0 ? clean + "[" + cfg.extras.join(",") + "]" : clean;
  const constraints = constraintsFile ? ["-c", constraintsFile] : [];
  return [
    { cmd: ["uv", "venv", "-q", "--python", PYTHON_VERSION, venv] },
    { cmd: ["uv", "pip", "install", "-q", "-p", venv, ...constraints, "-e", project, ...specs] },
  ];
}

/** Write an install step as one line, with the local paths replaced by placeholders. */
export function describeStep(
  step: InstallStep,
  paths: { clean: string; venv: string; constraints?: string },
): string {
  const env = Object.entries(step.env ?? {}).map(([k, v]) => k + "=" + v);
  const text = [...env, ...step.cmd]
    .join(" ")
    .split(paths.clean)
    .join("<clean>")
    .split(paths.venv)
    .join("<venv>");
  return paths.constraints ? text.split(paths.constraints).join("<constraints>") : text;
}

/** Return the stored packages when the stored data is at `sha`. Another sha gets no constraints, because its tree can need other versions. */
export function pinnedPackages(
  stored: { sha: string; packages: string[] } | null,
  sha: string,
): string[] {
  return stored && stored.sha === sha ? stored.packages : [];
}

/** List the installed packages as `name==version` lines, without editable installs. */
export function freezePackages(venv: string): string[] {
  return sh(["uv", "pip", "freeze", "--exclude-editable", "-p", venv])
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l !== "")
    .sort();
}

/** Clone at the pinned sha, then create the venv and install unless the venv exists. Constrain the install to `packages` when given. */
export function setup(
  root: string,
  cfg: RepoConfig,
  pinnedSha: string,
  packages: string[] = [],
): { env: Env; sha: string; install: string[] } {
  const { clean, sha } = prepareClone(root, cfg.url, pinnedSha);
  const venv = join(root, "venv");
  const constraints = join(root, "constraints.txt");
  if (packages.length > 0) writeFileSync(constraints, packages.join("\n") + "\n");
  const steps = installSteps(cfg, clean, venv, packages.length > 0 ? constraints : undefined);
  if (!existsSync(venv)) for (const s of steps) sh(s.cmd, s.cwd, s.env);
  const install = steps.map((s) => describeStep(s, { clean, venv, constraints }));
  return { env: { root, cfg, venv, clean, timeoutMs: PYTEST_TIMEOUT_MS }, sha, install };
}

export function summarize(report: Report, exitCode: number, testFiles: string[]): RunSummary {
  const failing = new Set<string>();
  for (const c of report.cases)
    if (c.bad) for (const f of casePaths(c.id, testFiles)) failing.add(f);
  return {
    exit_code: exitCode,
    tests: report.tests,
    failures: report.failures,
    errors: report.errors,
    skipped: report.skipped,
    failing_files: [...failing].sort(),
  };
}

/** Run one mutation in a fresh copy and return the failing node ids and the test files without a case. */
export async function runMutation(
  env: Env,
  m: Mutation,
  testFiles: string[],
  tag: string,
): Promise<RawResult> {
  const tree = copyTree(env, tag);
  const base = { id: m.id, file: m.file, kind: m.kind };
  try {
    const insertAfter = m.kind === "raise-at-import" ? analyze(join(tree, m.file)).insertAfter : 0;
    applyMutation(tree, m, insertAfter);
    const run = await runPytest(env, tree, tag);
    if (run.timedOut)
      return { ...base, status: "timeout", badIds: [], unseenFiles: [...testFiles] };
    if (run.report === null)
      return { ...base, status: "startup-failure", badIds: [], unseenFiles: [...testFiles] };
    const seen = new Set(run.report.cases.flatMap((c) => mapCase(c.id, testFiles) ?? []));
    const badIds = run.report.cases
      .filter((c) => c.bad)
      .map((c) => c.id)
      .sort();
    return { ...base, status: "ran", badIds, unseenFiles: testFiles.filter((f) => !seen.has(f)) };
  } finally {
    rmSync(tree, { recursive: true, force: true });
  }
}

/** Build the raw result of a mutation that threw. All test files count as failing. */
export function errorResult(m: Mutation, testFiles: string[], e: unknown): RawResult {
  return {
    id: m.id,
    file: m.file,
    kind: m.kind,
    status: "error",
    badIds: [],
    unseenFiles: [...testFiles],
    error: e instanceof Error ? e.message : String(e),
  };
}

/** Run one mutation and turn an exception into an error result. */
export async function guarded(
  m: Mutation,
  testFiles: string[],
  runOne: () => Promise<RawResult>,
): Promise<RawResult> {
  try {
    return await runOne();
  } catch (e) {
    return errorResult(m, testFiles, e);
  }
}

/**
 * Apply the baseline exclusion to a raw result. A node id that fails in the baseline is dropped.
 * A file stays in the result when any other id in it fails.
 */
export function finalize(
  raw: RawResult,
  excluded: Set<string>,
  testFiles: string[],
): MutationResult {
  const failing = new Set(raw.unseenFiles);
  for (const id of raw.badIds)
    if (!excluded.has(id)) for (const f of casePaths(id, testFiles)) failing.add(f);
  const files = [...failing].sort();
  const outcome: Outcome =
    raw.status !== "ran" ? raw.status : files.length > 0 ? "failed" : "no-failure";
  const result: MutationResult = {
    id: raw.id,
    file: raw.file,
    kind: raw.kind,
    outcome,
    failing_test_files: files,
  };
  if (raw.error !== undefined) result.error = raw.error;
  return result;
}

/** Run `items` through `fn` with at most `jobs` in flight, in input order. `fn` returns null to skip. */
export async function pool<T, R>(
  items: T[],
  jobs: number,
  fn: (item: T, i: number) => Promise<R | null>,
): Promise<(R | null)[]> {
  const results = new Array<R | null>(items.length).fill(null);
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const i = next++;
      results[i] = await fn(items[i], i);
    }
  };
  await Promise.all(Array.from({ length: Math.min(jobs, items.length) }, worker));
  return results;
}

export interface RunAllOptions {
  mutations: Mutation[];
  jobs: number;
  deadline: number;
  testFiles: string[];
  excluded: Set<string>;
  runOne: (m: Mutation, i: number) => Promise<RawResult>;
  onResult?: (r: MutationResult) => void;
}

/** Run every mutation until the deadline. A mutation that throws gets an error result, so the others keep their results. */
export async function runAll(o: RunAllOptions): Promise<(MutationResult | null)[]> {
  return pool(o.mutations, o.jobs, async (m, i) => {
    if (Date.now() > o.deadline) return null;
    const result = finalize(
      await guarded(m, o.testFiles, () => o.runOne(m, i)),
      o.excluded,
      o.testFiles,
    );
    o.onResult?.(result);
    return result;
  });
}

export interface RerunComparison {
  status: "SAME" | "FLAKY" | "DIFF";
  result: MutationResult;
  onlyStored: string[];
  onlyRerun: string[];
}

function sameResult(a: MutationResult, b: MutationResult): boolean {
  return (
    a.outcome === b.outcome &&
    JSON.stringify(a.failing_test_files) === JSON.stringify(b.failing_test_files)
  );
}

/**
 * Compare a stored result with a rerun. A difference gets one more run.
 * It is DIFF only when both runs agree with each other and not with the stored result.
 */
export async function rerunCompare(
  stored: MutationResult,
  run: () => Promise<MutationResult>,
): Promise<RerunComparison> {
  const first = await run();
  const onlyStored = stored.failing_test_files.filter((f) => !first.failing_test_files.includes(f));
  const onlyRerun = first.failing_test_files.filter((f) => !stored.failing_test_files.includes(f));
  if (sameResult(stored, first)) return { status: "SAME", result: first, onlyStored, onlyRerun };
  const second = await run();
  const status = sameResult(stored, second) || !sameResult(first, second) ? "FLAKY" : "DIFF";
  return { status, result: first, onlyStored, onlyRerun };
}

/** Small seeded generator so a rerun picks the same mutations for the same seed. */
export function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Compare the reports of the baseline runs. A node id is a baseline failure when it fails in every run and flaky when it fails in some. */
export function analyzeBaseline(reports: Report[]): {
  testFiles: string[];
  failing: string[];
  flaky: string[];
} {
  const badSets = reports.map((r) => new Set(r.cases.filter((c) => c.bad).map((c) => c.id)));
  const everBad = [...new Set(badSets.flatMap((s) => [...s]))];
  const testFiles = [
    ...new Set(
      reports.flatMap((r) => r.cases.map((c) => fileOf(c.id)).filter((f) => f.endsWith(".py"))),
    ),
  ].sort();
  return {
    testFiles,
    failing: everBad.filter((id) => badSets.every((s) => s.has(id))).sort(),
    flaky: everBad.filter((id) => !badSets.every((s) => s.has(id))).sort(),
  };
}

/** Fail when the package imports from another place than the copy. The installed environment would hide a mutation. */
export function assertImportsFromCopy(env: Env): void {
  const probe = copyTree(env, "probe");
  const modName = basename(env.cfg.pkgDir);
  try {
    const modFile = sh(
      [
        join(env.venv, "bin/python"),
        "-c",
        "import " + modName + ";print(" + modName + ".__file__)",
      ],
      probe,
      { PYTHONPATH: resolve(probe, env.cfg.pythonPath) },
    ).trim();
    if (!realpathSync(modFile).startsWith(realpathSync(probe) + sep))
      throw new Error("package is not imported from the copy: " + modFile);
  } finally {
    rmSync(probe, { recursive: true, force: true });
  }
}

/** Run the baseline twice and return the summaries, the test files, the failing node ids and the flaky node ids. */
export async function baseline(env: Env) {
  const reports: Report[] = [];
  const logs: string[] = [];
  const exits: number[] = [];
  for (const n of [1, 2]) {
    const tree = copyTree(env, "baseline-" + n);
    const run = await runPytest(env, tree, "baseline-" + n);
    rmSync(tree, { recursive: true, force: true });
    if (!run.report)
      throw new Error(
        "baseline " +
          n +
          " wrote no report (exit " +
          run.exitCode +
          ", timed out " +
          run.timedOut +
          "):\n" +
          run.log.slice(-3000),
      );
    reports.push(run.report);
    exits.push(run.exitCode);
    logs.push(run.log.trim().split("\n").slice(-1)[0]);
  }
  const analysis = analyzeBaseline(reports);
  const runs = reports.map((r, i) => summarize(r, exits[i], analysis.testFiles));
  return { runs, logs, ...analysis };
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const cfg = REPOS[args.repo];
  const outPath = join(FIXTURE_DIR, args.repo + ".json");
  const existing = existsSync(outPath) ? JSON.parse(readFileSync(outPath, "utf8")) : null;
  const stored = args.rerun > 0 ? existing : null;
  const root = args.work ?? mkdtempSync(join(tmpdir(), "soll-pyoss-" + args.repo + "-"));
  mkdirSync(root, { recursive: true });
  console.error("work dir: " + root);

  const pinnedSha = stored?.sha ?? cfg.sha;
  const { env, sha, install } = setup(root, cfg, pinnedSha, pinnedPackages(existing, pinnedSha));
  const packages = freezePackages(env.venv);
  const python = sh([
    join(env.venv, "bin/python"),
    "-c",
    "import sys,pytest;print(sys.version.split()[0], pytest.__version__)",
  ])
    .trim()
    .split(" ");
  assertImportsFromCopy(env);
  console.error("sha " + sha + ", python " + python[0] + ", pytest " + python[1]);

  const base = await baseline(env);
  base.runs.forEach((r, i) =>
    console.log(
      "baseline run " +
        (i + 1) +
        ": " +
        base.logs[i] +
        " | tests=" +
        r.tests +
        " failures=" +
        r.failures +
        " errors=" +
        r.errors +
        " skipped=" +
        r.skipped +
        " failing_files=" +
        r.failing_files.length,
    ),
  );
  const excluded = new Set([...base.failing, ...base.flaky]);
  console.log(
    "baseline: test_files=" +
      base.testFiles.length +
      " failing_tests_in_both=" +
      base.failing.length +
      " flaky_tests=" +
      base.flaky.length,
  );
  for (const id of base.failing) console.log("  baseline failure: " + id);
  for (const id of base.flaky) console.log("  baseline flaky: " + id);

  if (stored) {
    const list = listMutations(env.clean, cfg);
    const byId = new Map(list.map((m) => [m.id, m]));
    const done = stored.mutations.filter((m: MutationResult) => byId.has(m.id));
    const rnd = mulberry32(args.seed);
    const picks: MutationResult[] = [];
    const candidates = [...done];
    while (picks.length < args.rerun && candidates.length > 0)
      picks.push(candidates.splice(Math.floor(rnd() * candidates.length), 1)[0]);
    let diffs = 0;
    let flaky = 0;
    for (const p of picks) {
      const m = byId.get(p.id)!;
      const c = await rerunCompare(p, async () =>
        finalize(
          await guarded(m, base.testFiles, () => runMutation(env, m, base.testFiles, "rerun")),
          excluded,
          base.testFiles,
        ),
      );
      if (c.status === "DIFF") diffs++;
      if (c.status === "FLAKY") flaky++;
      console.log(
        c.status +
          " " +
          p.id +
          ": stored=" +
          p.outcome +
          "/" +
          p.failing_test_files.length +
          " rerun=" +
          c.result.outcome +
          "/" +
          c.result.failing_test_files.length,
      );
      if (c.status !== "SAME")
        console.log(
          "  only in stored " +
            JSON.stringify(c.onlyStored) +
            "\n  only in rerun  " +
            JSON.stringify(c.onlyRerun),
        );
    }
    console.log("rerun: " + picks.length + " mutations, " + diffs + " differ, " + flaky + " flaky");
    if (diffs > 0) process.exit(1);
    return;
  }

  const mutations = listMutations(env.clean, cfg);
  console.error(
    "mutations planned: " +
      mutations.length +
      ", jobs " +
      args.jobs +
      ", budget " +
      args.budgetMinutes +
      " min",
  );
  const start = Date.now();
  let finished = 0;
  const results = await runAll({
    mutations,
    jobs: args.jobs,
    deadline: start + args.budgetMinutes * 60 * 1000,
    testFiles: base.testFiles,
    excluded,
    runOne: (m, i) => runMutation(env, m, base.testFiles, "m" + i),
    onResult: (r) =>
      console.error(
        "[" +
          ++finished +
          "/" +
          mutations.length +
          "] " +
          r.id +
          ": " +
          r.outcome +
          " (" +
          r.failing_test_files.length +
          " files)",
      ),
  });
  const done = results.filter((r): r is MutationResult => r !== null);
  const skipped = mutations.filter((_, i) => results[i] === null).map((m) => m.id);
  const elapsed = Math.round((Date.now() - start) / 1000);

  const doc = {
    repo: cfg.url.replace("https://github.com/", "").replace(/\.git$/, ""),
    sha,
    python: python[0],
    pytest: python[1],
    install,
    packages,
    jobs: args.jobs,
    baseline_test_files: base.testFiles,
    baseline_runs: base.runs,
    baseline_failing_tests: base.failing,
    flaky_tests: base.flaky,
    budget_minutes: args.budgetMinutes,
    elapsed_seconds: elapsed,
    mutations: done,
    skipped_mutations: skipped,
  };
  mkdirSync(FIXTURE_DIR, { recursive: true });
  writeFileSync(outPath, JSON.stringify(doc, null, 2) + "\n");
  const count = (o: Outcome) => done.filter((r) => r.outcome === o).length;
  console.log(
    "summary " +
      args.repo +
      ": planned=" +
      mutations.length +
      " run=" +
      done.length +
      " with-failures=" +
      (done.length - count("no-failure")) +
      " (failed=" +
      count("failed") +
      " startup-failure=" +
      count("startup-failure") +
      " timeout=" +
      count("timeout") +
      " error=" +
      count("error") +
      ")" +
      " no-failure=" +
      count("no-failure") +
      " skipped=" +
      skipped.length +
      " elapsed=" +
      elapsed +
      "s",
  );
  console.log("wrote " + outPath);
}

if (import.meta.main) {
  for (const signal of ["SIGINT", "SIGTERM"] as const) process.on(signal, () => process.exit(130));
  main().catch((e) => {
    console.error("FAIL: " + (e instanceof Error ? e.message : e));
    process.exit(1);
  });
}
