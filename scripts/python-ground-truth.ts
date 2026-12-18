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
 *
 * Requires uv on PATH.
 */

import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

/** Latest pytest 8.x at the time of writing. Pin it so results are stable. */
const PYTEST_VERSION = "8.4.2";

const FIXTURE_DIR = resolve(import.meta.dir, "../crates/integration-tests/fixtures/python-ground-truth");
const REPO_DIR = join(FIXTURE_DIR, "repo");
const MUTATIONS_PATH = join(FIXTURE_DIR, "mutations.json");
const EXPECTED_PATH = join(FIXTURE_DIR, "expected.json");

const KINDS = ["raise-at-import", "break-return", "rename-symbol", "corrupt-data", "syntax-error"];

export interface Mutation {
  id: string;
  file: string;
  kind: string;
  find: string;
  replace: string;
  pattern: number;
  gap?: string;
  expect?: string;
}

export type Outcome = "failed" | "startup-failure" | "no-failure";

export interface MutationResult {
  outcome: Outcome;
  failing_test_files: string[];
  gap?: string;
  expect?: string;
}

export interface Expected {
  pytest: string;
  baseline_test_files: string[];
  mutations: Record<string, MutationResult>;
}

/** Read argv into flags. Unknown flags stop the run. */
export function parseArgs(argv: string[]) {
  const args = { write: false, check: false, jobs: 2, only: null as string[] | null };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--write") args.write = true;
    else if (a === "--check") args.check = true;
    else if (a === "--jobs") args.jobs = Math.max(1, Number(argv[++i]));
    else if (a === "--only") args.only = argv[++i].split(",");
    else throw new Error(`unknown argument: ${a}`);
  }
  if (args.write === args.check) throw new Error("pass exactly one of --write or --check");
  return args;
}

/** Return every `test_*.py` under `<repo>/tests`, as sorted repo-relative POSIX paths. */
export function listTestFiles(repo: string): string[] {
  const out: string[] = [];
  for (const rel of readdirSync(join(repo, "tests"), { recursive: true }) as string[]) {
    const posix = rel.split("\\").join("/");
    if (/(^|\/)test_[^/]*\.py$/.test(posix)) out.push(`tests/${posix}`);
  }
  return out.sort();
}

/** Load and validate mutations.json. Fails on a malformed entry or a duplicate id. */
export function loadMutations(path = MUTATIONS_PATH): Mutation[] {
  const list = JSON.parse(readFileSync(path, "utf8")) as Mutation[];
  const seen = new Set<string>();
  for (const m of list) {
    for (const key of ["id", "file", "kind", "find", "replace"] as const) {
      if (typeof m[key] !== "string" || m[key] === "") throw new Error(`mutation ${m.id}: bad field ${key}`);
    }
    if (!KINDS.includes(m.kind)) throw new Error(`mutation ${m.id}: unknown kind ${m.kind}`);
    if (!Number.isInteger(m.pattern)) throw new Error(`mutation ${m.id}: pattern must be an integer`);
    if (seen.has(m.id)) throw new Error(`duplicate mutation id: ${m.id}`);
    seen.add(m.id);
  }
  return list;
}

/** Apply one edit in place. The `find` text must occur exactly once. */
export function applyEdit(root: string, m: Mutation): void {
  const path = join(root, m.file);
  if (!existsSync(path)) throw new Error(`mutation ${m.id}: file not found: ${m.file}`);
  const text = readFileSync(path, "utf8");
  const count = text.split(m.find).length - 1;
  if (count !== 1) throw new Error(`mutation ${m.id}: find text occurs ${count} times in ${m.file}, expected 1`);
  writeFileSync(path, text.replace(m.find, () => m.replace));
}

export function xmlDecode(s: string): string {
  return s
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");
}

export interface Case {
  classname: string;
  name: string;
  bad: boolean;
}

/** Parse the `<testcase>` elements of a junit XML report. `bad` means failure or error. */
export function parseJunit(xml: string): Case[] {
  const cases: Case[] = [];
  const re = /<testcase\b([^>]*?)(?:\/>|>([\s\S]*?)<\/testcase>)/g;
  for (const match of xml.matchAll(re)) {
    const attrs: Record<string, string> = {};
    for (const a of match[1].matchAll(/([\w:-]+)="([^"]*)"/g)) attrs[a[1]] = xmlDecode(a[2]);
    const inner = match[2] ?? "";
    cases.push({
      classname: attrs.classname ?? "",
      name: attrs.name ?? "",
      bad: /<(failure|error)\b/.test(inner),
    });
  }
  return cases;
}

/**
 * Map a testcase id to test files. A collection error has an empty classname
 * and a dotted path in `name`. A normal case has the dotted module path in
 * `classname`, maybe followed by a class name. A directory id maps to every
 * test file under it.
 */
export function casePaths(c: Case, testFiles: string[]): string[] {
  const parts = (c.classname || c.name).split(".");
  for (let i = parts.length; i >= 1; i--) {
    const cand = parts.slice(0, i).join("/");
    if (testFiles.includes(`${cand}.py`)) return [`${cand}.py`];
    const under = testFiles.filter((f) => f.startsWith(`${cand}/`));
    if (under.length > 0) return under;
  }
  throw new Error(`cannot map testcase to a test file: classname=${c.classname} name=${c.name}`);
}

export interface RunOutput {
  exitCode: number;
  xml: string | null;
  log: string;
}

export function pytestCommand(xmlPath: string): string[] {
  return [
    "uv",
    "run",
    "--with",
    `pytest==${PYTEST_VERSION}`,
    "pytest",
    "-q",
    "-p",
    "no:cacheprovider",
    "--continue-on-collection-errors",
    `--junitxml=${xmlPath}`,
  ];
}

export function childEnv(env: Record<string, string | undefined>): Record<string, string | undefined> {
  return { ...env, PYTHONDONTWRITEBYTECODE: "1", PYTEST_ADDOPTS: "", PYTHONPATH: "" };
}

export async function runCommand(cmd: string[], cwd: string, env: Record<string, string | undefined>) {
  const proc = Bun.spawn(cmd, { cwd, env, stdout: "pipe", stderr: "pipe" });
  const [out, err] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
  const exitCode = await proc.exited;
  return { exitCode, log: out + err };
}

/** Run the full suite in `cwd`. Returns the exit code, the junit XML (or null), and the log. */
async function runPytest(cwd: string): Promise<RunOutput> {
  const xmlPath = join(cwd, "..", `${cwd.split("/").pop()}.junit.xml`);
  const { exitCode, log } = await runCommand(pytestCommand(xmlPath), cwd, childEnv(process.env));
  const xml = existsSync(xmlPath) ? readFileSync(xmlPath, "utf8") : null;
  rmSync(xmlPath, { force: true });
  return { exitCode, xml, log };
}

/** Run one mutation (or the baseline when `m` is null) in a fresh copy of repo/. */
async function runOne(m: Mutation | null, testFiles: string[]): Promise<MutationResult> {
  const tmp = mkdtempSync(join(tmpdir(), "soll-pygt-"));
  const root = join(tmp, "repo");
  try {
    cpSync(REPO_DIR, root, { recursive: true });
    if (m) applyEdit(root, m);
    return classifyRun(m, await runPytest(root), testFiles).result;
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}

export interface RunReport {
  result: MutationResult;
  errors: string[];
}

export function classifyRun(m: Mutation | null, run: RunOutput, testFiles: string[]): RunReport {
  {
    let failing: string[];
    let outcome: Outcome;
    if (run.xml === null) {
      if (!m) throw new Error(`baseline wrote no junit XML (exit ${run.exitCode}):\n${run.log}`);
      failing = [...testFiles];
      outcome = "startup-failure";
    } else {
      const cases = parseJunit(run.xml);
      const set = new Set<string>();
      const seen = new Set<string>();
      for (const c of cases) {
        for (const f of casePaths(c, testFiles)) {
          seen.add(f);
          if (c.bad) set.add(f);
        }
      }
      for (const f of testFiles) if (!seen.has(f)) set.add(f);
      failing = [...set].sort();
      outcome = failing.length > 0 ? "failed" : "no-failure";
      if (!m && (outcome !== "no-failure" || run.exitCode !== 0)) {
        throw new Error(`baseline must pass (exit ${run.exitCode}):\n${run.log}`);
      }
    }
    const result: MutationResult = { outcome, failing_test_files: failing };
    if (m?.gap) result.gap = m.gap;
    if (m?.expect) result.expect = m.expect;
    return { result, errors: [] };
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

export function findProblems(mutations: Mutation[], results: MutationResult[]): string[] {
  const problems: string[] = [];
  mutations.forEach((m, i) => {
    const r = results[i];
    if (m.expect === "no-failure" && r.outcome !== "no-failure") problems.push(`${m.id}: control failed tests: ${r.failing_test_files.join(", ")}`);
    if (m.expect !== "no-failure" && r.outcome === "no-failure") problems.push(`${m.id}: mutation broke no test and is not a control`);
  });
  return problems;
}

export function selectMutations(all: Mutation[], only: string[] | null): Mutation[] {
  return only ? all.filter((m) => only.includes(m.id)) : all;
}

export function diffExpected(expected: Expected, actual: Expected, partial: boolean): string[] {
  const diffs: string[] = [];
  if (expected.pytest !== actual.pytest) diffs.push(`pytest pin: expected ${expected.pytest}, got ${actual.pytest}`);
  if (JSON.stringify(expected.baseline_test_files) !== JSON.stringify(actual.baseline_test_files)) diffs.push("baseline_test_files differ");
  const ids = partial ? Object.keys(actual.mutations) : [...new Set([...Object.keys(expected.mutations), ...Object.keys(actual.mutations)])].sort();
  for (const id of ids) {
    const a = JSON.stringify(actual.mutations[id] ?? null);
    const e = JSON.stringify(expected.mutations[id] ?? null);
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
  const args = parseArgs(process.argv.slice(2));
  if (args.check && !existsSync(EXPECTED_PATH)) {
    console.error(`FAIL: ${EXPECTED_PATH} does not exist. Run with --write to create it.`);
    process.exit(1);
  }
  if (Bun.spawnSync(["uv", "--version"]).exitCode !== 0) throw new Error("uv is not installed or not on PATH");

  const testFiles = listTestFiles(REPO_DIR);
  const mutations = selectMutations(loadMutations(), args.only);

  console.error(`baseline: ${testFiles.length} test files, pytest ${PYTEST_VERSION}`);
  await runOne(null, testFiles);
  console.error("baseline: pass");

  let done = 0;
  const results = await pool(mutations, args.jobs, async (m) => {
    const r = await runOne(m, testFiles);
    console.error(`[${++done}/${mutations.length}] ${m.id}: ${r.outcome} (${r.failing_test_files.length} files)`);
    return r;
  });
  const actual: Expected = { pytest: PYTEST_VERSION, baseline_test_files: testFiles, mutations: {} };
  mutations.forEach((m, i) => {
    actual.mutations[m.id] = results[i];
  });
  const problems = findProblems(mutations, results);

  const failed = mutations.filter((_, i) => results[i].outcome !== "no-failure").length;
  const startup = mutations.filter((_, i) => results[i].outcome === "startup-failure").length;
  const controls = mutations.filter((m) => m.expect === "no-failure");
  const gaps = mutations.filter((m) => m.gap);
  console.log(`summary: mutations=${mutations.length} with-failures=${failed} startup-failures=${startup}`);
  for (const m of controls) console.log(`control ${m.id}: ${results[mutations.indexOf(m)].outcome}`);
  for (const m of gaps) console.log(`gap ${m.id} (${m.gap}): ${results[mutations.indexOf(m)].failing_test_files.join(", ")}`);
  if (problems.length > 0) {
    console.error(`FAIL: ${problems.length} problem(s):\n${problems.join("\n")}`);
    process.exit(1);
  }

  if (args.write) {
    if (args.only) throw new Error("--write cannot be combined with --only");
    writeFileSync(EXPECTED_PATH, serialize(actual));
    console.log(`wrote ${EXPECTED_PATH}`);
    return;
  }

  const expected = JSON.parse(readFileSync(EXPECTED_PATH, "utf8")) as Expected;
  const diffs = diffExpected(expected, actual, args.only !== null);
  if (diffs.length > 0) {
    console.error(`FAIL: result differs from expected.json:\n${diffs.join("\n")}`);
    process.exit(1);
  }
  console.log("check: result matches expected.json");
}

if (import.meta.main) {
  main().catch((e) => {
    console.error(`FAIL: ${e instanceof Error ? e.message : e}`);
    process.exit(1);
  });
}
