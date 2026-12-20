#!/usr/bin/env bun
/**
 * Compares the `soll affected pytest` selection with the pytest ground truth of each Python corpus.
 * Each mutation runs in a fresh git repository with the corpus as HEAD~1 and the mutation as HEAD.
 * Judges each mutation by the CI command of the plugin README: a failing file is missed when a `--deselect` string of its entry is a prefix of `<file>::`, or when CI starts no run for it.
 * Exits 1 when a mutation without a gap marker has a missed file, or when a mutation gives an error, in any corpus.
 * The report of each corpus has the counts, each miss and the median share of the test files that the CI command runs.
 *
 * Usage:
 *   bun scripts/python-soll-check.ts --soll target/debug/soll
 *   bun scripts/python-soll-check.ts --soll target/debug/soll --only <id>[,<id>]
 */

import { cpSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  FIXTURES,
  applyEdit,
  copyTracked,
  gitEnv,
  growOversizedModule,
  loadMutations,
  selectMutations,
  type Expected,
  type Fixture,
  type Mutation,
  type MutationResult,
} from "./python-ground-truth";

const DEFAULT_SOLL = resolve(import.meta.dir, "../target/debug/soll");
const REPOSITORY_ROOT = ".";

export interface Entry {
  rootdir: string;
  runAll: boolean;
  testFiles: string[];
  deselected: string[];
}

export interface Selection {
  runAll: boolean;
  entries: Entry[];
}

export type Status = "pass" | "miss" | "gap" | "control" | "error";

export interface Judgement {
  id: string;
  status: Status;
  failing: string[];
  selected: string[];
  missed: string[];
  selectedCount: number;
  share: number;
  gap?: string;
  error?: string;
}

interface PrintedEntry {
  rootdir: string;
  runAll?: boolean;
  testFiles?: string[];
  args?: string[];
}

interface Envelope {
  ok?: boolean;
  data?: { runAll?: boolean; projects?: PrintedEntry[] };
  errors?: { message?: string }[];
}

function repositoryPath(rootdir: string, file: string): string {
  return rootdir === REPOSITORY_ROOT ? file : `${rootdir}/${file}`;
}

function deselectedPrefixes(args: string[]): string[] {
  return args.flatMap((arg, i) => (args[i - 1] === "--deselect" ? [arg] : []));
}

/** Read the entries of a soll envelope: the root, the run mode, the test files and the `--deselect` prefixes of each. */
export function readSelection(value: unknown): Selection {
  const envelope = value as Envelope;
  if (envelope.ok !== true || !envelope.data) {
    const messages = (envelope.errors ?? []).map((error) => error.message ?? "").join("; ");
    throw new Error(`soll returned no selection: ${messages}`);
  }
  const entries = (envelope.data.projects ?? []).map((entry) => ({
    rootdir: entry.rootdir,
    runAll: entry.runAll === true,
    testFiles: entry.testFiles ?? [],
    deselected: deselectedPrefixes(entry.args ?? []),
  }));
  return { runAll: envelope.data.runAll === true, entries };
}

function isBelow(file: string, root: string): boolean {
  return root === REPOSITORY_ROOT || file.startsWith(`${root}/`);
}

function nearestEntry(file: string, selection: Selection): Entry | undefined {
  const holders = selection.entries.filter((entry) => isBelow(file, entry.rootdir));
  return holders.sort((a, b) => b.rootdir.length - a.rootdir.length)[0];
}

function startsRun(entry: Entry): boolean {
  return entry.runAll || entry.testFiles.length > 0;
}

function relativeTo(file: string, rootdir: string): string {
  return rootdir === REPOSITORY_ROOT ? file : file.slice(rootdir.length + 1);
}

function deselects(prefix: string, file: string): boolean {
  return `${file}::`.startsWith(prefix);
}

/**
 * Tell whether the CI command of the plugin README runs the items of a file.
 * CI starts the run of the entry with the nearest root, only when it runs all or lists a test file.
 * That run collects the full initial paths. Pytest deselects an item when its node id starts with a `--deselect` string, so a file is skipped when `<file>::` starts with one.
 */
export function isRun(file: string, selection: Selection): boolean {
  if (selection.runAll) return true;
  const entry = nearestEntry(file, selection);
  if (!entry || !startsRun(entry)) return false;
  return entry.runAll || !entry.deselected.some((prefix) => deselects(prefix, relativeTo(file, entry.rootdir)));
}

function listedFiles(selection: Selection): string[] {
  const files = selection.entries
    .filter((entry) => !entry.runAll)
    .flatMap((entry) => entry.testFiles.map((file) => repositoryPath(entry.rootdir, file)));
  return [...new Set(files)].sort();
}

function describeSelection(selection: Selection): string[] {
  if (selection.runAll) return [`runAll:${REPOSITORY_ROOT}`];
  const runAllRoots = selection.entries.filter((entry) => entry.runAll).map((entry) => `runAll:${entry.rootdir}`);
  return runAllRoots.length > 0 ? runAllRoots : listedFiles(selection);
}

/** Compare one selection with the failing files of the ground truth. A gap or a control never fails the run. */
export function judge(
  m: Mutation,
  truth: MutationResult,
  selection: Selection,
  allTestFiles: string[],
): Judgement {
  const failing = truth.failing_test_files;
  const missed = failing.filter((file) => !isRun(file, selection));
  const selectedCount = allTestFiles.filter((file) => isRun(file, selection)).length;
  const status: Status =
    m.expect === "no-failure" ? "control" : m.gap ? "gap" : missed.length === 0 ? "pass" : "miss";
  const judgement: Judgement = {
    id: m.id,
    status,
    failing,
    selected: describeSelection(selection),
    missed,
    selectedCount,
    share: allTestFiles.length === 0 ? 0 : selectedCount / allTestFiles.length,
  };
  if (m.gap) judgement.gap = m.gap;
  return judgement;
}

export function median(values: number[]): number {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

function list(files: string[]): string {
  return files.length === 0 ? "(none)" : files.join(",");
}

function round(value: number): number {
  return Math.round(value * 1000) / 1000;
}

/** Render the summary line of a corpus, then one line for each miss, error, gap and control, then the share of each mutation. */
export function summarize(corpus: string, judgements: Judgement[], testFileCount: number): string[] {
  const count = (status: Status) => judgements.filter((j) => j.status === status).length;
  const shares = judgements.filter((j) => j.status !== "error").map((j) => j.share);
  const lines = [
    `summary: corpus=${corpus} mutations=${judgements.length} pass=${count("pass")} miss=${count("miss")} gap=${count("gap")} control=${count("control")} error=${count("error")} median-share=${round(median(shares))} test-files=${testFileCount}`,
  ];
  for (const j of judgements.filter((j) => j.status === "miss"))
    lines.push(`miss ${j.id}: failing=${list(j.failing)} selected=${list(j.selected)} missed=${list(j.missed)}`);
  for (const j of judgements.filter((j) => j.status === "error"))
    lines.push(`error ${j.id}: ${j.error}`);
  for (const j of judgements.filter((j) => j.gap !== undefined))
    lines.push(`gap ${j.id} (${j.gap}): missed=${list(j.missed)} selected=${list(j.selected)}`);
  for (const j of judgements.filter((j) => j.gap !== undefined && j.missed.length === 0))
    lines.push(`stale ${j.id} (${j.gap}): soll selects each failing file, so the marker is out of date`);
  for (const j of judgements.filter((j) => j.status === "control"))
    lines.push(`control ${j.id}: selected ${j.selectedCount}/${testFileCount}`);
  for (const j of judgements)
    lines.push(`share ${j.id}: ${j.selectedCount}/${testFileCount} (${j.status})`);
  return lines;
}

export function hasFailure(judgements: Judgement[]): boolean {
  return judgements.some((j) => j.status === "miss" || j.status === "error");
}

function git(repo: string, args: string[]): void {
  const run = Bun.spawnSync(
    ["git", "-c", "commit.gpgsign=false", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", ...args],
    { cwd: repo, env: gitEnv(process.env) },
  );
  if (run.exitCode !== 0) throw new Error(`git ${args.join(" ")} failed: ${run.stderr.toString().trim()}`);
}

function commitAll(repo: string, message: string): void {
  git(repo, ["add", "--all"]);
  git(repo, ["commit", "-q", "-m", message]);
}

/** Copy `source` to `repo`, grow the oversized module of the main corpus, commit, apply the mutation and commit again, so that HEAD~1 is the corpus. */
export function prepareRepository(source: string, repo: string, m: Mutation, fixture: Fixture): void {
  cpSync(source, repo, { recursive: true });
  if (fixture.runsPath === null) growOversizedModule(repo);
  git(repo, ["init", "-q", "--template="]);
  commitAll(repo, "corpus");
  applyEdit(repo, m);
  commitAll(repo, `mutation ${m.id}`);
}

function runSoll(soll: string, repo: string): Selection {
  const run = Bun.spawnSync([soll, "affected", "pytest", "--base", "HEAD~1"], {
    cwd: repo,
    env: gitEnv(process.env),
  });
  const stdout = run.stdout.toString();
  try {
    return readSelection(JSON.parse(stdout));
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    throw new Error(`${reason} (exit ${run.exitCode}) ${run.stderr.toString().trim().slice(0, 400)}`);
  }
}

/** The mutations of a corpus that `only` names. A filter without an id of the corpus gives none. */
export function mutationsOfCorpus(fixture: Fixture, only: string[] | null): Mutation[] {
  const all = loadMutations(fixture.mutationsPath);
  const own = only?.filter((id) => all.some((m) => m.id === id)) ?? null;
  return own?.length === 0 ? [] : selectMutations(all, own);
}

function checkOne(soll: string, fixture: Fixture, source: string, m: Mutation, expected: Expected): Judgement {
  const truth = expected.mutations[m.id];
  const tmp = mkdtempSync(join(tmpdir(), "soll-check-"));
  try {
    if (!truth) throw new Error("expected.json has no result for this mutation");
    const repo = join(tmp, "repo");
    prepareRepository(source, repo, m, fixture);
    return judge(m, truth, runSoll(soll, repo), expected.baseline_test_files);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    return { id: m.id, status: "error", failing: truth?.failing_test_files ?? [], selected: [], missed: [], selectedCount: 0, share: 0, error: message };
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}

function parseArgs(argv: string[]): { soll: string; only: string[] | null } {
  const args = { soll: DEFAULT_SOLL, only: null as string[] | null };
  for (let i = 0; i < argv.length; i++) {
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) throw new Error(`${argv[i]} needs a value`);
    if (argv[i] === "--soll") args.soll = resolve(value);
    else if (argv[i] === "--only") args.only = value.split(",");
    else throw new Error(`unknown argument: ${argv[i]}`);
    i++;
  }
  return args;
}

function checkCorpus(soll: string, fixture: Fixture, only: string[] | null): Judgement[] {
  const mutations = mutationsOfCorpus(fixture, only);
  if (mutations.length === 0) return [];
  const expected = JSON.parse(readFileSync(fixture.expectedPath, "utf8")) as Expected;
  const snapshot = mkdtempSync(join(tmpdir(), "soll-check-src-"));
  try {
    const source = join(snapshot, "repo");
    copyTracked(fixture.repo, source);
    const judgements = mutations.map((m, i) => {
      const judgement = checkOne(soll, fixture, source, m, expected);
      console.error(`${fixture.name} [${i + 1}/${mutations.length}] ${m.id}: ${judgement.status}`);
      return judgement;
    });
    for (const line of summarize(fixture.name, judgements, expected.baseline_test_files.length))
      console.log(line);
    return judgements;
  } finally {
    rmSync(snapshot, { recursive: true, force: true });
  }
}

function main(): void {
  const args = parseArgs(process.argv.slice(2));
  const known = new Set(FIXTURES.flatMap((f) => loadMutations(f.mutationsPath).map((m) => m.id)));
  for (const id of args.only ?? []) if (!known.has(id)) throw new Error(`unknown mutation id: ${id}`);
  const judgements = FIXTURES.flatMap((fixture) => checkCorpus(args.soll, fixture, args.only));
  if (hasFailure(judgements)) process.exitCode = 1;
}

if (import.meta.main) {
  try {
    main();
  } catch (error) {
    console.error(`FAIL: ${error instanceof Error ? error.message : error}`);
    process.exit(1);
  }
}
