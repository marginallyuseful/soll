#!/usr/bin/env bun
/**
 * Builds the pytest ground truth for the synthetic Python corpus: the test
 * files that fail in a full pytest run for each mutation in mutations.json.
 *
 * Usage:
 *   bun scripts/python-ground-truth.ts --write            # regenerate expected.json
 *   bun scripts/python-ground-truth.ts --check            # exit 1 when the result differs
 *   bun scripts/python-ground-truth.ts --check --only <id>[,<id>]
 *   bun scripts/python-ground-truth.ts --check --jobs 2   # parallel runs (default 2)
 *   bun scripts/python-ground-truth.ts --check --timeout 120   # seconds per pytest run (default 120)
 *
 * Requires uv on PATH.
 */

import {
  appendFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";

/** Latest pytest 8.x at the time of writing. Pin it so results are stable. */
export const PYTEST_VERSION = "8.4.2";

/** The interpreter version passed to `uv run --python`. A newer default would change the results. */
export const PYTHON_VERSION = "3.12.3";

/** The pytest dependencies at the versions that uv resolved for pytest 8.4.2. A float would change the runs. */
export const PYTEST_DEPENDENCY_PINS = ["pluggy==1.7.0", "iniconfig==2.3.1", "packaging==26.4"];

/** The pytest-mock pin for the `mocker.patch` pattern. It needs only pytest, so it adds no other float. */
export const PYTEST_MOCK_PIN = "pytest-mock==3.15.1";

/**
 * The subprojects that uv installs as editable, so a mutation of their source applies:
 * a `pytest11` entry point in `pyproject.toml`, in `setup.py`, in `[tool.poetry.plugins]` and in `setup.cfg`,
 * and a src layout that only the build config names.
 */
export const EDITABLE_PROJECTS = [
  "./localplug",
  "./setuppy_plug",
  "./buildsrc",
  "./poetryplug",
  "./cfgplug",
];

const DEFAULT_TIMEOUT_SECONDS = 120;
const FIXTURE_DIR = resolve(
  import.meta.dir,
  "../crates/integration-tests/fixtures/python-ground-truth",
);
const REPO_DIR = join(FIXTURE_DIR, "repo");
const MUTATIONS_PATH = join(FIXTURE_DIR, "mutations.json");
const EXPECTED_PATH = join(FIXTURE_DIR, "expected.json");

const GAP_MARKERS = [
  "production-read",
  "param-computed-caller",
  "exec-import",
  "sys-modules-alias",
  "test-order",
];
const EXPECT_VALUES = ["no-failure"];
const TEST_ROOTS = ["tests", "docs"];
const PYTEST_DEFAULT_DOCTEST_GLOBS = ["test*.txt"];
const PYTEST_DEFAULT_PYTHON_FILES = ["test_*.py", "*_test.py"];
const KINDS = [
  "raise-at-import",
  "raise-at-call",
  "break-return",
  "rename-symbol",
  "corrupt-data",
  "syntax-error",
  "add-file",
  "delete-file",
];
const STARTUP_LOG =
  /ImportError while loading conftest|Error importing plugin|_pytest[\\/]config[\\/]__init__\.py", line \d+, in (consider_\w+|import_plugin|_import_plugin_specs|_preparse|_prepareconfig)|^ERROR: |^usage: /m;

export interface Mutation {
  id: string;
  file: string;
  kind: string;
  find?: string;
  replace?: string;
  content?: string;
  pattern: number;
  gap?: string;
  expect?: string;
}

export type Outcome = "failed" | "startup-failure" | "no-failure" | "infra-error";

export interface MutationResult {
  outcome: Outcome;
  failing_test_files: string[];
  skipped_test_files?: string[];
  gap?: string;
  expect?: string;
}

export interface Expected {
  pytest: string;
  python: string;
  baseline_test_files: string[];
  mutations: Record<string, MutationResult>;
}

export type CaseStatus = "passed" | "failed" | "skipped";

export interface Case {
  classname: string;
  name: string;
  status: CaseStatus;
}

export interface RunOutput {
  exitCode: number;
  xml: string | null;
  log: string;
  timedOut?: boolean;
}

export interface RunReport {
  result: MutationResult;
  errors: string[];
}

interface Args {
  write: boolean;
  check: boolean;
  jobs: number;
  timeout: number;
  only: string[] | null;
}

function positiveInteger(flag: string, text: string): number {
  if (!/^[1-9]\d*$/.test(text))
    throw new Error(`${flag} must be a positive integer, got "${text}"`);
  return Number(text);
}

/** Read argv into flags. A bad flag or value stops the run before any pytest run starts. */
export function parseArgs(argv: string[]): Args {
  const args: Args = {
    write: false,
    check: false,
    jobs: 2,
    timeout: DEFAULT_TIMEOUT_SECONDS,
    only: null,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const value = () => {
      const v = argv[++i];
      if (v === undefined || v.startsWith("--")) throw new Error(`${a} needs a value`);
      return v;
    };
    if (a === "--write") args.write = true;
    else if (a === "--check") args.check = true;
    else if (a === "--jobs") args.jobs = positiveInteger(a, value());
    else if (a === "--timeout") args.timeout = positiveInteger(a, value());
    else if (a === "--only") args.only = value().split(",");
    else throw new Error(`unknown argument: ${a}`);
  }
  if (args.write === args.check) throw new Error("pass exactly one of --write or --check");
  if (args.write && args.only) throw new Error("--write cannot be combined with --only");
  return args;
}

type IniValue = string | string[] | undefined;

function iniOptions(config: string): Record<string, IniValue> {
  const parsed = Bun.TOML.parse(config) as {
    tool?: { pytest?: { ini_options?: Record<string, IniValue> } };
  };
  return parsed.tool?.pytest?.ini_options ?? {};
}

function words(value: IniValue): string[] {
  if (value === undefined) return [];
  return Array.isArray(value) ? value : value.split(/\s+/).filter(Boolean);
}

function addopts(config: string): string[] {
  return words(iniOptions(config).addopts);
}

/** Return the `--doctest-glob` values of `addopts` in a pyproject.toml text. Without one, pytest uses `test*.txt`. */
export function doctestGlobs(config: string): string[] {
  const args = addopts(config);
  const globs = args.flatMap((arg, i) => {
    if (arg === "--doctest-glob") return args[i + 1] === undefined ? [] : [args[i + 1]];
    return arg.startsWith("--doctest-glob=") ? [arg.slice("--doctest-glob=".length)] : [];
  });
  return globs.length > 0 ? globs : PYTEST_DEFAULT_DOCTEST_GLOBS;
}

/** Return the `python_files` globs of a pyproject.toml text, or the pytest default. */
export function pythonFiles(config: string): string[] {
  const globs = words(iniOptions(config).python_files);
  return globs.length > 0 ? globs : PYTEST_DEFAULT_PYTHON_FILES;
}

/** Translate an fnmatch pattern to a regex. As in Python fnmatch, `*` and `?` also match a `/`. */
export function fnmatchRegex(pattern: string): RegExp {
  let out = "";
  for (let i = 0; i < pattern.length; i++) {
    const ch = pattern[i];
    const close = ch === "[" ? pattern.indexOf("]", i + 2) : -1;
    if (ch === "*") out += ".*";
    else if (ch === "?") out += ".";
    else if (close !== -1) {
      const body = pattern.slice(i + 1, close).replace(/[\\\]^]/g, "\\$&");
      out += body.startsWith("!") ? `[^${body.slice(1)}]` : `[${body}]`;
      i = close;
    } else out += ch.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&");
  }
  return new RegExp(`^${out}$`, "s");
}

/**
 * Match a `python_files` or `--doctest-glob` glob as pytest `fnmatch_ex` does.
 * A glob without a slash matches the basename. A glob with a slash matches the end of the absolute path.
 */
export function matchesPytestGlob(glob: string, repoPath: string): boolean {
  if (!glob.includes("/")) return new Bun.Glob(glob).match(repoPath.split("/").pop() ?? "");
  return fnmatchRegex(`*/${glob}`).test(`/${repoPath}`);
}

/**
 * Return the files that pytest can run, as sorted repo-relative POSIX paths under `tests` and `docs`:
 * the `python_files` matches, the doctest glob matches, and with `--doctest-modules` each `.py` file.
 */
export function listTestFiles(repo: string): string[] {
  const configPath = join(repo, "pyproject.toml");
  const config = existsSync(configPath) ? readFileSync(configPath, "utf8") : "";
  const globs = [...pythonFiles(config), ...doctestGlobs(config)];
  const doctestModules = addopts(config).includes("--doctest-modules");
  const isTestFile = (repoPath: string) =>
    (doctestModules && repoPath.endsWith(".py")) || globs.some((g) => matchesPytestGlob(g, repoPath));
  const out: string[] = [];
  for (const root of TEST_ROOTS) {
    if (!existsSync(join(repo, root))) continue;
    for (const rel of readdirSync(join(repo, root), { recursive: true }) as string[]) {
      const posix = rel.split("\\").join("/");
      if (isTestFile(`${root}/${posix}`)) out.push(`${root}/${posix}`);
    }
  }
  return out.sort();
}

/** Drop the git location variables of the host, so that a git hook cannot point `git ls-files` at another repository. */
export function gitEnv(env: Record<string, string | undefined>): Record<string, string | undefined> {
  return Object.fromEntries(
    Object.entries(env).filter(([key]) => key !== "GIT_DIR" && key !== "GIT_WORK_TREE"),
  );
}

/**
 * Copy the files that git tracks and that the working tree has, so that a scratch test file or a
 * `.venv` cannot change a result, and a deleted file stays deleted.
 */
export function copyTracked(src: string, dst: string): void {
  const listing = Bun.spawnSync(["git", "ls-files", "-z", "--cached"], {
    cwd: src,
    env: gitEnv(process.env),
  });
  if (listing.exitCode !== 0)
    throw new Error(`git ls-files failed in ${src}: ${listing.stderr.toString().trim()}`);
  for (const rel of listing.stdout.toString().split("\0").filter(Boolean)) {
    if (!existsSync(join(src, rel))) continue;
    mkdirSync(dirname(join(dst, rel)), { recursive: true });
    cpSync(join(src, rel), join(dst, rel));
  }
}

/** Load and validate mutations.json. Fails on a malformed entry, an unknown gap or expect value, or a duplicate id. */
export function loadMutations(path = MUTATIONS_PATH): Mutation[] {
  const list = JSON.parse(readFileSync(path, "utf8")) as Mutation[];
  const seen = new Set<string>();
  const requireText = (
    m: Mutation,
    key: "id" | "file" | "kind" | "find" | "replace" | "content",
  ) => {
    if (typeof m[key] !== "string" || m[key] === "")
      throw new Error(`mutation ${m.id}: bad field ${key}`);
  };
  for (const m of list) {
    for (const key of ["id", "file", "kind"] as const) requireText(m, key);
    if (!KINDS.includes(m.kind)) throw new Error(`mutation ${m.id}: unknown kind ${m.kind}`);
    if (m.kind === "delete-file") {
      if (m.find !== undefined || m.replace !== undefined || m.content !== undefined)
        throw new Error(`mutation ${m.id}: delete-file takes no content, find or replace`);
    } else
      for (const key of m.kind === "add-file"
        ? (["content"] as const)
        : (["find", "replace"] as const))
        requireText(m, key);
    if (!Number.isInteger(m.pattern))
      throw new Error(`mutation ${m.id}: pattern must be an integer`);
    if (m.gap !== undefined && !GAP_MARKERS.includes(m.gap))
      throw new Error(`mutation ${m.id}: unknown gap marker ${m.gap}`);
    if (m.expect !== undefined && !EXPECT_VALUES.includes(m.expect))
      throw new Error(`mutation ${m.id}: unknown expect value ${m.expect}`);
    if (seen.has(m.id)) throw new Error(`duplicate mutation id: ${m.id}`);
    seen.add(m.id);
  }
  return list;
}

/** Return the mutations named by --only, or all of them. An unknown id stops the run. */
export function selectMutations(all: Mutation[], only: string[] | null): Mutation[] {
  if (!only) return all;
  const known = new Set(all.map((m) => m.id));
  for (const id of only) if (!known.has(id)) throw new Error(`unknown mutation id: ${id}`);
  return all.filter((m) => only.includes(m.id));
}

/**
 * Apply one mutation in place. An edit needs `find` to occur exactly once.
 * An add-file mutation creates a new file and refuses to overwrite one.
 * A delete-file mutation removes an existing file.
 */
export function applyEdit(root: string, m: Mutation): void {
  const path = join(root, m.file);
  if (m.kind === "add-file") {
    if (existsSync(path)) throw new Error(`mutation ${m.id}: file already exists: ${m.file}`);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, m.content ?? "");
    return;
  }
  if (!existsSync(path)) throw new Error(`mutation ${m.id}: file not found: ${m.file}`);
  if (m.kind === "delete-file") {
    rmSync(path);
    return;
  }
  const { find, replace } = m;
  if (find === undefined || replace === undefined)
    throw new Error(`mutation ${m.id}: find and replace are required`);
  const text = readFileSync(path, "utf8");
  const count = text.split(find).length - 1;
  if (count !== 1)
    throw new Error(`mutation ${m.id}: find text occurs ${count} times in ${m.file}, expected 1`);
  writeFileSync(
    path,
    text.replace(find, () => replace),
  );
}

const NAMED_ENTITIES: Record<string, string> = { quot: '"', apos: "'", lt: "<", gt: ">", amp: "&" };

/** Decode the named and numeric XML entities in one pass, so `&amp;#46;` stays `&#46;`. */
export function xmlDecode(s: string): string {
  return s.replace(/&(#x[0-9a-fA-F]+|#\d+|quot|apos|lt|gt|amp);/g, (match, entity: string) => {
    if (entity in NAMED_ENTITIES) return NAMED_ENTITIES[entity];
    const code = entity[1] === "x" ? parseInt(entity.slice(2), 16) : parseInt(entity.slice(1), 10);
    return code <= 0x10ffff ? String.fromCodePoint(code) : match;
  });
}

/** Parse the `<testcase>` elements of a junit XML report. A failure or error element means failed. */
export function parseJunit(xml: string): Case[] {
  const cases: Case[] = [];
  const re = /<testcase\b([^>]*?)(?:\/>|>([\s\S]*?)<\/testcase>)/g;
  for (const match of xml.matchAll(re)) {
    const attrs: Record<string, string> = {};
    for (const a of match[1].matchAll(/([\w:-]+)="([^"]*)"/g)) attrs[a[1]] = xmlDecode(a[2]);
    const inner = match[2] ?? "";
    const status: CaseStatus = /<(failure|error)\b/.test(inner)
      ? "failed"
      : /<skipped\b/.test(inner)
        ? "skipped"
        : "passed";
    cases.push({ classname: attrs.classname ?? "", name: attrs.name ?? "", status });
  }
  return cases;
}

function moduleId(testFile: string): string {
  return testFile.replace(/\.py$/, "").split("/").join(".");
}

/**
 * Map a testcase to its test file with the dotted id in `classname`, or in `name` for a collection error.
 * Only the directory id of a collection error maps to many files. No match gives [].
 */
export function casePaths(c: Case, testFiles: string[]): string[] {
  if (c.classname === "") {
    if (c.name === "") return [];
    const exact = testFiles.filter((f) => moduleId(f) === c.name);
    return exact.length > 0 ? exact : testFiles.filter((f) => moduleId(f).startsWith(`${c.name}.`));
  }
  const matches = testFiles.filter(
    (f) => c.classname === moduleId(f) || c.classname.startsWith(`${moduleId(f)}.`),
  );
  matches.sort((a, b) => moduleId(b).length - moduleId(a).length);
  return matches.slice(0, 1);
}

function isStartupFailure(run: RunOutput): boolean {
  return run.exitCode >= 1 && run.exitCode <= 4 && STARTUP_LOG.test(run.log);
}

/** Return the files of `testFiles` that have at least one testcase in a junit report. */
export function filesWithCases(xml: string, testFiles: string[]): string[] {
  return [...new Set(parseJunit(xml).flatMap((c) => casePaths(c, testFiles)))].sort();
}

/**
 * Turn one pytest run into a result and run errors. A file of `requiredFiles` without a testcase fails.
 * A run without a report is a startup failure only with exit code 1 to 4 and a conftest, plugin or
 * usage error in the log. Any other run without a report is an infra error.
 */
export function classifyRun(
  m: Mutation | null,
  run: RunOutput,
  testFiles: string[],
  requiredFiles: string[] = testFiles,
): RunReport {
  const errors: string[] = [];
  let outcome: Outcome;
  let failing: string[] = [];
  let skipped: string[] = [];
  if (run.timedOut) {
    outcome = "infra-error";
    errors.push("pytest run timed out");
  } else if (run.xml === null) {
    if (isStartupFailure(run)) {
      outcome = "startup-failure";
      failing = [...requiredFiles];
      if (!m) errors.push(`baseline failed at startup (exit ${run.exitCode})`);
    } else {
      outcome = "infra-error";
      errors.push(
        `no junit XML and no conftest, plugin or usage error in the log (exit ${run.exitCode})`,
      );
    }
  } else {
    if (run.exitCode !== 0 && run.exitCode !== 1)
      errors.push(`pytest exit code ${run.exitCode} with a junit report`);
    const failed = new Set<string>();
    const skippedSet = new Set<string>();
    const seen = new Set<string>();
    const unmapped = new Set<string>();
    for (const c of parseJunit(run.xml)) {
      const files = casePaths(c, testFiles);
      if (files.length === 0)
        unmapped.add(`cannot map testcase to a test file: classname=${c.classname} name=${c.name}`);
      for (const f of files) {
        seen.add(f);
        if (c.status === "failed") failed.add(f);
        if (c.status === "skipped") skippedSet.add(f);
      }
    }
    errors.push(...unmapped);
    for (const f of requiredFiles) if (!seen.has(f)) failed.add(f);
    failing = [...failed].sort();
    skipped = [...skippedSet].filter((f) => !failed.has(f)).sort();
    outcome = failing.length > 0 ? "failed" : "no-failure";
  }
  if (!m && run.xml !== null) {
    if (outcome !== "no-failure" || run.exitCode !== 0)
      errors.push(`baseline must pass (exit ${run.exitCode})`);
    if (skipped.length > 0)
      errors.push(`baseline must not skip a test file: ${skipped.join(", ")}`);
  }
  const result: MutationResult = { outcome, failing_test_files: failing };
  if (skipped.length > 0) result.skipped_test_files = skipped;
  if (m?.gap) result.gap = m.gap;
  if (m?.expect) result.expect = m.expect;
  return { result, errors };
}

/** Return one problem line for each infra error, failing control, and mutation that breaks and skips nothing. */
export function findProblems(mutations: Mutation[], results: MutationResult[]): string[] {
  const problems: string[] = [];
  mutations.forEach((m, i) => {
    const r = results[i];
    if (r.outcome === "infra-error") problems.push(`${m.id}: infra error, no usable result`);
    else if (m.expect === "no-failure" && r.outcome !== "no-failure")
      problems.push(`${m.id}: control failed tests: ${r.failing_test_files.join(", ")}`);
    else if (m.expect !== "no-failure" && r.outcome === "no-failure" && !r.skipped_test_files)
      problems.push(`${m.id}: mutation broke no test, skipped none, and is not a control`);
  });
  return problems;
}

export function pytestCommand(xmlPath: string): string[] {
  return [
    "uv",
    "run",
    "--no-config",
    "--python",
    PYTHON_VERSION,
    "--with",
    `pytest==${PYTEST_VERSION}`,
    ...PYTEST_DEPENDENCY_PINS.flatMap((pin) => ["--with", pin]),
    "--with",
    PYTEST_MOCK_PIN,
    ...EDITABLE_PROJECTS.flatMap((project) => ["--with-editable", project]),
    "pytest",
    "-q",
    "-p",
    "no:cacheprovider",
    "--continue-on-collection-errors",
    `--junitxml=${xmlPath}`,
  ];
}

/** Drop the host pytest, Python, virtualenv, uv and fixture `GT_*` settings so that the host cannot change a result. */
export function childEnv(
  env: Record<string, string | undefined>,
): Record<string, string | undefined> {
  const kept = Object.entries(env).filter(
    ([key]) => !/^(PYTEST_|PYTHON|UV_|GT_)/.test(key) && key !== "VIRTUAL_ENV",
  );
  return { ...Object.fromEntries(kept), PYTHONDONTWRITEBYTECODE: "1", PYTHONPATH: "" };
}

function descendants(pid: number): number[] {
  const children = Bun.spawnSync(["pgrep", "-P", String(pid)])
    .stdout.toString()
    .split("\n")
    .filter(Boolean)
    .map(Number);
  return children.flatMap((child) => [...descendants(child), child]);
}

function tryKill(pid: number): boolean {
  try {
    return process.kill(pid, "SIGKILL");
  } catch {
    return false;
  }
}

function killTree(pid: number): void {
  for (const target of [...descendants(pid), pid]) tryKill(target);
}

/** Run a command and kill its whole process tree after `timeoutMs`. A killed child of uv would keep the pipes open. */
export async function runCommand(
  cmd: string[],
  cwd: string,
  env: Record<string, string | undefined>,
  timeoutMs: number,
) {
  const proc = Bun.spawn(cmd, { cwd, env, stdout: "pipe", stderr: "pipe" });
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    killTree(proc.pid);
  }, timeoutMs);
  const [out, err] = await Promise.all([
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
  ]);
  const exitCode = await proc.exited;
  clearTimeout(timer);
  return { exitCode, log: out + err, timedOut };
}

async function runPytest(cwd: string, timeoutMs: number): Promise<RunOutput> {
  const xmlPath = join(cwd, "..", `${cwd.split("/").pop()}.junit.xml`);
  const { exitCode, log, timedOut } = await runCommand(
    pytestCommand(xmlPath),
    cwd,
    childEnv(process.env),
    timeoutMs,
  );
  const xml = existsSync(xmlPath) ? readFileSync(xmlPath, "utf8") : null;
  rmSync(xmlPath, { force: true });
  return { exitCode, xml, log, timedOut };
}

interface RunOptions {
  source: string;
  timeoutMs: number;
  logDir: string;
}

/** The module that pattern 75 needs above the 2 MiB file limit of soll. The repository keeps only its small head. */
export const OVERSIZED_MODULE = "src/oversized/big.py";
const OVERSIZED_MIN_BYTES = 2 * 1024 * 1024 + 4096;

/** Append a string constant to the oversized module in the copy, so that the module is larger than 2 MiB. */
function growOversizedModule(root: string): void {
  const path = join(root, OVERSIZED_MODULE);
  if (!existsSync(path)) throw new Error(`oversized module not found: ${OVERSIZED_MODULE}`);
  appendFileSync(path, `\n\nPADDING = "${"a".repeat(OVERSIZED_MIN_BYTES)}"\n`);
}

/**
 * Copy the snapshot to `root`, grow the oversized module and apply `m`. Return the candidate test files of the mutated copy,
 * so that a mutation of `python_files` maps the files that its new glob collects.
 */
export function prepareRun(source: string, root: string, m: Mutation | null): string[] {
  cpSync(source, root, { recursive: true });
  growOversizedModule(root);
  if (m) applyEdit(root, m);
  return listTestFiles(root);
}

interface MutationRun {
  run: RunOutput;
  candidates: string[];
}

/** Run one mutation (or the baseline when `m` is null) in a fresh copy of the tracked snapshot. Keeps the log in `logDir`. */
async function runOne(m: Mutation | null, options: RunOptions): Promise<MutationRun> {
  const tmp = mkdtempSync(join(tmpdir(), "soll-pygt-"));
  const root = join(tmp, "repo");
  try {
    const candidates = prepareRun(options.source, root, m);
    const run = await runPytest(root, options.timeoutMs);
    writeFileSync(
      join(options.logDir, `${m?.id ?? "baseline"}.log`),
      `exit ${run.exitCode}${run.timedOut ? " (timed out)" : ""}\n${run.log}`,
    );
    return { run, candidates };
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}

/** Run `items` through `fn` with at most `jobs` in flight. Keeps input order in the result. */
async function pool<T, R>(items: T[], jobs: number, fn: (item: T) => Promise<R>): Promise<R[]> {
  const results = new Array<R>(items.length);
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const i = next++;
      results[i] = await fn(items[i]);
    }
  };
  await Promise.all(Array.from({ length: Math.min(jobs, items.length) }, worker));
  return results;
}

function canonicalJson(value: unknown): string {
  const sortKeys = (_key: string, v: unknown) =>
    v && typeof v === "object" && !Array.isArray(v)
      ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1)))
      : v;
  return JSON.stringify(value, sortKeys);
}

/** Compare two results. Object key order does not count. A partial run compares only the ids it ran. */
export function diffExpected(expected: Expected, actual: Expected, partial: boolean): string[] {
  const diffs: string[] = [];
  if (expected.pytest !== actual.pytest)
    diffs.push(`pytest pin: expected ${expected.pytest}, got ${actual.pytest}`);
  if (expected.python !== actual.python)
    diffs.push(`python pin: expected ${expected.python}, got ${actual.python}`);
  if (canonicalJson(expected.baseline_test_files) !== canonicalJson(actual.baseline_test_files))
    diffs.push("baseline_test_files differ");
  const ids = partial
    ? Object.keys(actual.mutations)
    : [...new Set([...Object.keys(expected.mutations), ...Object.keys(actual.mutations)])].sort();
  for (const id of ids) {
    const a = canonicalJson(actual.mutations[id] ?? null);
    const e = canonicalJson(expected.mutations[id] ?? null);
    if (a !== e) diffs.push(`${id}:\n  expected ${e}\n  actual   ${a}`);
  }
  return diffs;
}

/** Serialize with sorted mutation ids so two runs give the same bytes. */
function serialize(e: Expected): string {
  const sorted: Record<string, MutationResult> = {};
  for (const id of Object.keys(e.mutations).sort()) sorted[id] = e.mutations[id];
  return `${JSON.stringify({ ...e, mutations: sorted }, null, 2)}\n`;
}

async function main() {
  const snapshot = mkdtempSync(join(tmpdir(), "soll-pygt-src-"));
  const logDir = mkdtempSync(join(tmpdir(), "soll-pygt-logs-"));
  let keepLogs = false;
  try {
    keepLogs = await checkOrWrite(snapshot, logDir);
  } finally {
    rmSync(snapshot, { recursive: true, force: true });
    if (!keepLogs) rmSync(logDir, { recursive: true, force: true });
  }
  if (keepLogs) process.exit(1);
}

/** Run the baseline and the mutations, then write or compare expected.json. Returns true on a failure. */
async function checkOrWrite(snapshot: string, logDir: string): Promise<boolean> {
  const args = parseArgs(process.argv.slice(2));
  if (args.check && !existsSync(EXPECTED_PATH)) {
    throw new Error(`${EXPECTED_PATH} does not exist. Run with --write to create it.`);
  }
  if (Bun.spawnSync(["uv", "--version"]).exitCode !== 0)
    throw new Error("uv is not installed or not on PATH");

  const mutations = selectMutations(loadMutations(), args.only);
  const source = join(snapshot, "repo");
  copyTracked(REPO_DIR, source);
  const candidates = listTestFiles(source);
  const options: RunOptions = { source, timeoutMs: args.timeout * 1000, logDir };
  const stop = (message: string): true => {
    console.error(`FAIL: ${message}\nlogs: ${logDir}`);
    return true;
  };

  console.error(
    `baseline: ${candidates.length} candidate files, pytest ${PYTEST_VERSION}, python ${PYTHON_VERSION}`,
  );
  const { run: baselineRun } = await runOne(null, options);
  const testFiles = baselineRun.xml === null ? candidates : filesWithCases(baselineRun.xml, candidates);
  const baseline = classifyRun(null, baselineRun, candidates, testFiles);
  if (baseline.errors.length > 0)
    return stop(`baseline has ${baseline.errors.length} error(s):\n${baseline.errors.join("\n")}`);
  console.error(`baseline: pass, ${testFiles.length} test files`);

  let done = 0;
  const reports = await pool(mutations, args.jobs, async (m) => {
    const mutated = await runOne(m, options);
    const report = classifyRun(m, mutated.run, mutated.candidates, testFiles);
    console.error(
      `[${++done}/${mutations.length}] ${m.id}: ${report.result.outcome} (${report.result.failing_test_files.length} files)`,
    );
    return report;
  });
  const results = reports.map((r) => r.result);
  const actual: Expected = {
    pytest: PYTEST_VERSION,
    python: PYTHON_VERSION,
    baseline_test_files: testFiles,
    mutations: {},
  };
  mutations.forEach((m, i) => {
    actual.mutations[m.id] = results[i];
  });
  const problems = [
    ...mutations.flatMap((m, i) => reports[i].errors.map((error) => `${m.id}: ${error}`)),
    ...findProblems(mutations, results),
  ];

  const failed = results.filter(
    (r) => r.outcome === "failed" || r.outcome === "startup-failure",
  ).length;
  const startup = results.filter((r) => r.outcome === "startup-failure").length;
  const skipOnly = results.filter((r) => r.skipped_test_files && r.outcome === "no-failure").length;
  console.log(
    `summary: mutations=${mutations.length} with-failures=${failed} startup-failures=${startup} skip-only=${skipOnly}`,
  );
  for (const [i, m] of mutations.entries()) {
    if (m.expect === "no-failure") console.log(`control ${m.id}: ${results[i].outcome}`);
  }
  for (const [i, m] of mutations.entries()) {
    if (m.gap) console.log(`gap ${m.id} (${m.gap}): ${results[i].failing_test_files.join(", ")}`);
  }
  for (const [i, m] of mutations.entries()) {
    const skippedFiles = results[i].skipped_test_files;
    if (skippedFiles) console.log(`skip ${m.id}: ${skippedFiles.join(", ")}`);
  }
  if (problems.length > 0) return stop(`${problems.length} problem(s):\n${problems.join("\n")}`);

  if (args.write) {
    writeFileSync(EXPECTED_PATH, serialize(actual));
    console.log(`wrote ${EXPECTED_PATH}`);
    return false;
  }

  const expected = JSON.parse(readFileSync(EXPECTED_PATH, "utf8")) as Expected;
  const diffs = diffExpected(expected, actual, args.only !== null);
  if (diffs.length > 0) return stop(`result differs from expected.json:\n${diffs.join("\n")}`);
  console.log("check: result matches expected.json");
  return false;
}

if (import.meta.main) {
  main().catch((e) => {
    console.error(`FAIL: ${e instanceof Error ? e.message : e}`);
    process.exit(1);
  });
}
