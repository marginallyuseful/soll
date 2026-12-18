#!/usr/bin/env bun
/**
 * Builds the pytest ground truth for public Python repositories: the test
 * files that fail in a full pytest run when one source file breaks.
 *
 * Usage:
 *   bun scripts/python-oss-ground-truth.ts --repo flask --write
 *   bun scripts/python-oss-ground-truth.ts --repo httpx --write --jobs 1
 *   bun scripts/python-oss-ground-truth.ts --repo flask --rerun 5 --seed 1
 *
 * Options:
 *   --repo <flask|httpx>   repository to measure (required)
 *   --write                clone, run baseline twice, run all mutations, write the JSON file
 *   --rerun <n>            rerun n random mutations from the JSON file and compare
 *   --seed <n>             seed for the random pick of --rerun (default 1)
 *   --jobs <n>             parallel pytest runs (default 2; httpx tests use a fixed port, so use 1)
 *   --budget-minutes <n>   stop starting mutations after n minutes (default 60)
 *   --work <dir>           reuse this work directory (default: a new temporary directory)
 *
 * Requires git and uv on PATH. The repositories are cloned from GitHub.
 */

import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";

const FIXTURE_DIR = resolve(import.meta.dir, "../crates/integration-tests/fixtures/python-oss-ground-truth");
const MUTATION_MARK = 'raise RuntimeError("soll-mutation")';
const BAD_DATA_LINE = "{% soll-mutation %}\n";
const PYTEST_TIMEOUT_MS = 10 * 60 * 1000;

export interface RepoConfig {
  url: string;
  pkgDir: string;
  pythonPath: string;
  testDirs: string[];
  extras: string[];
  requirementsFile?: string;
  requirementNames?: string[];
  installPackages?: string[];
}

export const REPOS: Record<string, RepoConfig> = {
  flask: {
    url: "https://github.com/pallets/flask.git",
    pkgDir: "src/flask",
    pythonPath: "src",
    testDirs: ["tests"],
    extras: [],
    installPackages: ["asgiref", "pytest", "python-dotenv"],
  },
  httpx: {
    url: "https://github.com/encode/httpx.git",
    pkgDir: "httpx",
    pythonPath: ".",
    testDirs: ["tests"],
    extras: ["brotli", "cli", "http2", "socks", "zstd"],
    requirementsFile: "requirements.txt",
    requirementNames: ["chardet", "cryptography", "pytest", "trio", "trustme", "uvicorn"],
  },
};

export type Kind = "raise-at-import" | "break-function" | "corrupt-data";
export type Outcome = "failed" | "startup-failure" | "no-failure";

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
  file: string;
  name: string;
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
  const args: Args = { repo: "", write: false, rerun: 0, seed: 1, jobs: 2, budgetMinutes: 60, work: null };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--repo") args.repo = argv[++i];
    else if (a === "--write") args.write = true;
    else if (a === "--rerun") args.rerun = Number(argv[++i]);
    else if (a === "--seed") args.seed = Number(argv[++i]);
    else if (a === "--jobs") args.jobs = Math.max(1, Number(argv[++i]));
    else if (a === "--budget-minutes") args.budgetMinutes = Number(argv[++i]);
    else if (a === "--work") args.work = resolve(argv[++i]);
    else throw new Error(`unknown argument: ${a}`);
  }
  if (!REPOS[args.repo]) throw new Error(`pass --repo with one of: ${Object.keys(REPOS).join(", ")}`);
  if (args.write === args.rerun > 0) throw new Error("pass exactly one of --write or --rerun <n>");
  return args;
}

/** Run a command and return its output. Throws on a non-zero exit. */
export function sh(cmd: string[], cwd?: string, env?: Record<string, string>): string {
  const p = Bun.spawnSync(cmd, { cwd, env: { ...process.env, ...env } });
  const out = p.stdout.toString() + p.stderr.toString();
  if (p.exitCode !== 0) throw new Error(`command failed (${p.exitCode}): ${cmd.join(" ")}\n${out}`);
  return out;
}

/** Return every file under `root` as sorted POSIX paths relative to `root`. */
export function walk(root: string): string[] {
  const out: string[] = [];
  for (const rel of readdirSync(root, { recursive: true, withFileTypes: true })) {
    if (!rel.isFile()) continue;
    const full = join(rel.parentPath, rel.name);
    const posix = full.slice(root.length + 1).split("\\").join("/");
    if (posix.split("/").some((p) => p === "__pycache__" || p === ".git")) continue;
    out.push(posix);
  }
  return out.sort();
}

const ANALYZE_PY = `
import ast, json, sys
src = open(sys.argv[1], encoding="utf-8").read()
tree = ast.parse(src)
lines = src.splitlines()
last = 0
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
    if first.lineno == node.lineno or text[: first.col_offset].strip() != "":
        continue
    funcs.append({"name": node.name, "line": first.lineno, "endLine": node.end_lineno, "indent": text[: first.col_offset]})
print(json.dumps({"insertAfter": last, "functions": funcs}))
`;

/** Parse one Python file with the host Python and return the insert point and module-level functions. */
export function analyze(path: string): { insertAfter: number; functions: { name: string; line: number; endLine: number; indent: string }[] } {
  return JSON.parse(sh(["python3", "-I", "-c", ANALYZE_PY, path]));
}

/** List every mutation for the clean tree, in a fixed order. */
export function listMutations(root: string, cfg: RepoConfig): Mutation[] {
  const all = walk(root);
  const out: Mutation[] = [];
  const pkgFiles = all.filter((f) => f.startsWith(`${cfg.pkgDir}/`) && f.endsWith(".py"));
  for (const f of pkgFiles) out.push({ id: `raise-at-import:${f}`, file: f, kind: "raise-at-import" });
  for (const f of all.filter((x) => basename(x) === "conftest.py")) {
    out.push({ id: `raise-at-import:${f}`, file: f, kind: "raise-at-import" });
  }
  for (const f of pkgFiles) {
    const seen = new Map<string, number>();
    for (const fn of analyze(join(root, f)).functions.slice(0, 3)) {
      const n = (seen.get(fn.name) ?? 0) + 1;
      seen.set(fn.name, n);
      const name = n > 1 ? `${fn.name}@${fn.line}` : fn.name;
      out.push({ id: `break-function:${f}::${name}`, file: f, kind: "break-function", line: fn.line, endLine: fn.endLine, indent: fn.indent });
    }
  }
  const testSources = all
    .filter((f) => cfg.testDirs.some((d) => f.startsWith(`${d}/`)) && f.endsWith(".py"))
    .map((f) => readFileSync(join(root, f), "utf8"))
    .join("\n");
  for (const f of all) {
    if (!cfg.testDirs.some((d) => f.startsWith(`${d}/`)) || f.endsWith(".py") || f.endsWith(".pyc")) continue;
    if (testSources.includes(basename(f))) out.push({ id: `corrupt-data:${f}`, file: f, kind: "corrupt-data" });
  }
  return out;
}

/** Apply one mutation in place in a copy of the clean tree. */
export function applyMutation(root: string, m: Mutation, insertAfter: number): void {
  const path = join(root, m.file);
  if (m.kind === "corrupt-data") {
    writeFileSync(path, BAD_DATA_LINE);
    return;
  }
  const lines = readFileSync(path, "utf8").split("\n");
  if (m.kind === "raise-at-import") {
    lines.splice(insertAfter, 0, MUTATION_MARK);
  } else {
    lines.splice(m.line! - 1, m.endLine! - m.line! + 1, `${m.indent}${MUTATION_MARK}`);
  }
  writeFileSync(path, lines.join("\n"));
}

function xmlDecode(s: string): string {
  return s.replace(/&quot;/g, '"').replace(/&apos;/g, "'").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
}

/** Parse a junit XML report (xunit1 family, which carries the `file` attribute). */
export function parseJunit(xml: string): Report {
  const cases: Case[] = [];
  for (const match of xml.matchAll(/<testcase\b([^>]*?)(?:\/>|>([\s\S]*?)<\/testcase>)/g)) {
    const attrs: Record<string, string> = {};
    for (const a of match[1].matchAll(/([\w:-]+)="([^"]*)"/g)) attrs[a[1]] = xmlDecode(a[2]);
    const inner = match[2] ?? "";
    cases.push({ file: attrs.file ?? "", name: attrs.name ?? "", bad: /<(failure|error)\b/.test(inner) });
  }
  const suite = xml.match(/<testsuite\b([^>]*)>/)?.[1] ?? "";
  const num = (k: string) => Number(suite.match(new RegExp(`\\b${k}="(\\d+)"`))?.[1] ?? 0);
  return { cases, tests: num("tests"), failures: num("failures"), errors: num("errors"), skipped: num("skipped") };
}

/**
 * Map a testcase to test files. A normal case has a `file` attribute. A
 * collection error has a path or a dotted module in `name`. A directory or a
 * conftest.py maps to every known test file under its directory.
 */
export function casePaths(c: Case, testFiles: string[]): string[] {
  const raw = (c.file || c.name).split("::")[0];
  const candidates = [raw, raw.replace(/\.py$/, "").split(".").join("/") + ".py", raw.split(".").join("/")];
  for (const cand of candidates) {
    if (testFiles.includes(cand)) return [cand];
    const dir = cand.endsWith(".py") ? dirname(cand) : cand;
    const under = testFiles.filter((f) => f.startsWith(`${dir}/`));
    if (under.length > 0 && (cand.endsWith("conftest.py") || !cand.endsWith(".py"))) return under;
  }
  console.error(`warning: cannot map testcase file=${c.file} name=${c.name}; counting all test files`);
  return [...testFiles];
}

export interface Env {
  root: string;
  cfg: RepoConfig;
  venv: string;
  clean: string;
}

export interface RawRun {
  exitCode: number;
  report: Report | null;
  log: string;
}

/** Run the full suite in a tree. The tree comes first on PYTHONPATH, so it wins over the editable install. */
export async function runPytest(env: Env, tree: string, tag: string): Promise<RawRun> {
  const xmlPath = join(env.root, "runs", `${tag}.junit.xml`);
  mkdirSync(dirname(xmlPath), { recursive: true });
  const cmd = [
    join(env.venv, "bin/python"),
    "-m",
    "pytest",
    "-q",
    "-p",
    "no:cacheprovider",
    "--continue-on-collection-errors",
    "-o",
    "junit_family=xunit1",
    `--junitxml=${xmlPath}`,
  ];
  const proc = Bun.spawn(cmd, {
    cwd: tree,
    env: { ...process.env, PYTHONDONTWRITEBYTECODE: "1", PYTEST_ADDOPTS: "", PYTHONPATH: resolve(tree, env.cfg.pythonPath) },
    stdout: "pipe",
    stderr: "pipe",
    timeout: PYTEST_TIMEOUT_MS,
    killSignal: "SIGKILL",
  });
  const [out, err] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
  const exitCode = await proc.exited;
  const xml = existsSync(xmlPath) && exitCode !== 137 ? readFileSync(xmlPath, "utf8") : null;
  rmSync(xmlPath, { force: true });
  return { exitCode, report: xml ? parseJunit(xml) : null, log: out + err };
}

export function copyTree(env: Env, tag: string): string {
  const dest = join(env.root, "copies", tag);
  rmSync(dest, { recursive: true, force: true });
  cpSync(env.clean, dest, { recursive: true, filter: (src) => basename(src) !== ".git" });
  return dest;
}

/** Clone at the remote default branch head, create the venv, install the project and its test requirements. */
export function setup(root: string, cfg: RepoConfig, pinnedSha: string | null): { env: Env; sha: string; install: string[] } {
  const clean = join(root, "clean");
  const venv = join(root, "venv");
  const install: string[] = [];
  if (!existsSync(clean)) {
    sh(["git", "clone", "-q", cfg.url, clean]);
    if (pinnedSha) sh(["git", "checkout", "-q", pinnedSha], clean);
  }
  const sha = sh(["git", "rev-parse", "HEAD"], clean).trim();
  if (!existsSync(venv)) {
    sh(["uv", "venv", "-q", "--python", "3.12", venv]);
    const specs: string[] = [...(cfg.installPackages ?? [])];
    if (cfg.requirementsFile) {
      const names = new Set(cfg.requirementNames);
      for (const line of readFileSync(join(clean, cfg.requirementsFile), "utf8").split("\n")) {
        const m = line.match(/^([A-Za-z0-9_.-]+)(?:\[[^\]]*\])?==/);
        if (m && names.has(m[1].toLowerCase())) specs.push(line.trim());
      }
    }
    const project = cfg.extras.length > 0 ? `${clean}[${cfg.extras.join(",")}]` : clean;
    const cmd = ["uv", "pip", "install", "-q", "-p", venv, "-e", project, ...specs];
    install.push(cmd.join(" ").split(clean).join("<clean>"));
    sh(cmd);
  }
  return { env: { root, cfg, venv, clean }, sha, install };
}

export function summarize(report: Report, exitCode: number, testFiles: string[]): RunSummary {
  const failing = new Set<string>();
  for (const c of report.cases) if (c.bad) for (const f of casePaths(c, testFiles)) failing.add(f);
  return {
    exit_code: exitCode,
    tests: report.tests,
    failures: report.failures,
    errors: report.errors,
    skipped: report.skipped,
    failing_files: [...failing].sort(),
  };
}

/** Run one mutation in a fresh copy and return failing test files, before baseline exclusion. */
export async function runMutation(env: Env, m: Mutation, testFiles: string[], tag: string): Promise<MutationResult> {
  const tree = copyTree(env, tag);
  try {
    const insertAfter = m.kind === "raise-at-import" ? analyze(join(tree, m.file)).insertAfter : 0;
    applyMutation(tree, m, insertAfter);
    const run = await runPytest(env, tree, tag);
    let failing: string[];
    let outcome: Outcome;
    if (run.report === null) {
      failing = [...testFiles];
      outcome = "startup-failure";
    } else {
      const set = new Set<string>();
      const seen = new Set<string>();
      for (const c of run.report.cases) {
        for (const f of casePaths(c, testFiles)) {
          seen.add(f);
          if (c.bad) set.add(f);
        }
      }
      for (const f of testFiles) if (!seen.has(f)) set.add(f);
      failing = [...set].sort();
      outcome = failing.length > 0 ? "failed" : "no-failure";
    }
    return { id: m.id, file: m.file, kind: m.kind, outcome, failing_test_files: failing };
  } finally {
    rmSync(tree, { recursive: true, force: true });
  }
}

/** Apply the baseline exclusion to a raw result. */
export function exclude(r: MutationResult, excluded: Set<string>): MutationResult {
  const failing = r.failing_test_files.filter((f) => !excluded.has(f));
  const outcome: Outcome = r.outcome === "startup-failure" ? r.outcome : failing.length > 0 ? "failed" : "no-failure";
  return { ...r, outcome, failing_test_files: failing };
}

/** Run `items` through `fn` with at most `jobs` in flight, in input order. `fn` returns null to skip. */
export async function pool<T, R>(items: T[], jobs: number, fn: (item: T, i: number) => Promise<R | null>): Promise<(R | null)[]> {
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

/** Run the baseline twice and return the summaries, the test files and the flaky files. */
export async function baseline(env: Env) {
  const runs: RunSummary[] = [];
  const reports: Report[] = [];
  const logs: string[] = [];
  const exits: number[] = [];
  for (const n of [1, 2]) {
    const tree = copyTree(env, `baseline-${n}`);
    const run = await runPytest(env, tree, `baseline-${n}`);
    rmSync(tree, { recursive: true, force: true });
    if (!run.report) throw new Error(`baseline ${n} wrote no junit XML (exit ${run.exitCode}):\n${run.log.slice(-3000)}`);
    reports.push(run.report);
    exits.push(run.exitCode);
    logs.push(run.log.trim().split("\n").slice(-1)[0]);
  }
  const testFiles = [...new Set(reports.flatMap((r) => r.cases.map((c) => c.file).filter((f) => f !== "")))].sort();
  reports.forEach((r, i) => runs.push(summarize(r, exits[i], testFiles)));
  const a = new Set(runs[0].failing_files);
  const b = new Set(runs[1].failing_files);
  const flaky = [...new Set([...a, ...b])].filter((f) => a.has(f) !== b.has(f)).sort();
  const failing = [...a].filter((f) => b.has(f)).sort();
  return { runs, logs, testFiles, flaky, failing };
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const cfg = REPOS[args.repo];
  const outPath = join(FIXTURE_DIR, `${args.repo}.json`);
  const stored = args.rerun > 0 ? JSON.parse(readFileSync(outPath, "utf8")) : null;
  const root = args.work ?? mkdtempSync(join(tmpdir(), `soll-pyoss-${args.repo}-`));
  mkdirSync(root, { recursive: true });
  console.error(`work dir: ${root}`);

  const { env, sha, install } = setup(root, cfg, stored?.sha ?? null);
  const python = sh([join(env.venv, "bin/python"), "-c", "import sys,pytest;print(sys.version.split()[0], pytest.__version__)"]).trim().split(" ");
  const probe = copyTree(env, "probe");
  const modName = basename(cfg.pkgDir);
  const modFile = sh([join(env.venv, "bin/python"), "-c", `import ${modName};print(${modName}.__file__)`], probe, { PYTHONPATH: resolve(probe, cfg.pythonPath) }).trim();
  rmSync(probe, { recursive: true, force: true });
  if (!modFile.startsWith(probe)) throw new Error(`package is not imported from the copy: ${modFile}`);
  console.error(`sha ${sha}, python ${python[0]}, pytest ${python[1]}`);

  const base = await baseline(env);
  base.runs.forEach((r, i) => console.log(`baseline run ${i + 1}: ${base.logs[i]} | tests=${r.tests} failures=${r.failures} errors=${r.errors} skipped=${r.skipped} failing_files=${r.failing_files.length}`));
  const excluded = new Set([...base.failing, ...base.flaky]);
  console.log(`baseline: test_files=${base.testFiles.length} failing_in_both=${base.failing.length} flaky=${base.flaky.length}`);

  if (stored) {
    const list = listMutations(env.clean, cfg);
    const byId = new Map(list.map((m) => [m.id, m]));
    const done = stored.mutations.filter((m: MutationResult) => byId.has(m.id));
    const rnd = mulberry32(args.seed);
    const picks: MutationResult[] = [];
    const pool_ = [...done];
    while (picks.length < args.rerun && pool_.length > 0) picks.push(pool_.splice(Math.floor(rnd() * pool_.length), 1)[0]);
    let diffs = 0;
    for (const p of picks) {
      const raw = await runMutation(env, byId.get(p.id)!, base.testFiles, "rerun");
      const r = exclude(raw, excluded);
      const same = r.outcome === p.outcome && JSON.stringify(r.failing_test_files) === JSON.stringify(p.failing_test_files);
      if (!same) diffs++;
      console.log(`${same ? "SAME" : "DIFF"} ${p.id}: stored=${p.outcome}/${p.failing_test_files.length} rerun=${r.outcome}/${r.failing_test_files.length}`);
      if (!same) console.log(`  stored ${JSON.stringify(p.failing_test_files)}\n  rerun  ${JSON.stringify(r.failing_test_files)}`);
    }
    console.log(`rerun: ${picks.length} mutations, ${diffs} differ`);
    if (diffs > 0) process.exit(1);
    return;
  }

  const mutations = listMutations(env.clean, cfg);
  console.error(`mutations planned: ${mutations.length}, jobs ${args.jobs}, budget ${args.budgetMinutes} min`);
  const start = Date.now();
  const budgetMs = args.budgetMinutes * 60 * 1000;
  let finished = 0;
  const results = await pool(mutations, args.jobs, async (m, i) => {
    if (Date.now() - start > budgetMs) return null;
    const r = exclude(await runMutation(env, m, base.testFiles, `m${i}`), excluded);
    console.error(`[${++finished}/${mutations.length}] ${m.id}: ${r.outcome} (${r.failing_test_files.length} files)`);
    return r;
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
    baseline_test_files: base.testFiles,
    baseline_runs: base.runs,
    flaky_files: base.flaky,
    baseline_failures: base.failing,
    budget_minutes: args.budgetMinutes,
    elapsed_seconds: elapsed,
    mutations: done,
    skipped_mutations: skipped,
  };
  mkdirSync(FIXTURE_DIR, { recursive: true });
  writeFileSync(outPath, `${JSON.stringify(doc, null, 2)}\n`);
  const count = (o: Outcome) => done.filter((r) => r.outcome === o).length;
  console.log(
    `summary ${args.repo}: planned=${mutations.length} run=${done.length} with-failures=${done.length - count("no-failure")} (failed=${count("failed")} startup-failure=${count("startup-failure")}) no-failure=${count("no-failure")} skipped=${skipped.length} elapsed=${elapsed}s`,
  );
  console.log(`wrote ${outPath}`);
}

if (import.meta.main) {
  main().catch((e) => {
    console.error(`FAIL: ${e instanceof Error ? e.message : e}`);
    process.exit(1);
  });
}
