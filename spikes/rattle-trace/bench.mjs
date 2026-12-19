import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { affectedClosure, auditOne, inspectClosure, isTest, selectTests, sourceFiles } from "./audit.mjs";
import { rattle, runCommand, storePath, tracedEnv } from "./runner.mjs";

const args = process.argv.slice(2);
const get = (flag, def) => {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : def;
};
const root = path.resolve(get("--root"));
const soll = path.resolve(get("--soll"));
const store = path.resolve(get("--store"));
const commits = fs.readFileSync(get("--commits"), "utf8").split("\n").filter(Boolean);
const jobs = Number(get("--jobs", "4"));
const outFile = path.resolve(get("--out"));
const vitest = get("--vitest", "node_modules/.bin/vitest");
const fullEvery = args.includes("--full-each");
const ignore = (get("--ignore", "") || "").split(",").filter(Boolean);
const scope = get("--scope", "packages");
const vflags = get("--vflags", "");
const memLimitKb = Number(get("--mem-limit-mb", "3200")) * 1024;
const patterns = [`${scope}/**/*.test.ts`, `${scope}/**/*.test.tsx`];
const rssKb = () =>
  execFileSync("ps", ["-eo", "rss="], { encoding: "utf8" })
    .split("\n")
    .reduce((s, x) => s + (Number(x) || 0), 0);
let peakKb = 0;
const memTimer = setInterval(() => {
  const k = rssKb();
  if (k > peakKb) peakKb = k;
  if (k > memLimitKb) {
    console.error("memory limit reached", k / 1024, "MiB");
    results.peakRssMb = peakKb / 1024;
    results.abortedForMemory = true;
    save();
    process.exit(3);
  }
}, 1000);

const git = (...a) => execFileSync("git", a, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 }).trim();
const checkout = (rev) => git("checkout", "-q", "--detach", rev);
const testsAt = () => git("ls-files", ...patterns).split("\n").filter(Boolean);
const cmdFor = (t) => `${vitest} run ${vflags} ${t}`;
const log = (...m) => console.error(new Date().toISOString().slice(11, 19), ...m);

const results = fs.existsSync(outFile) ? JSON.parse(fs.readFileSync(outFile, "utf8")) : { commits: [] };
const save = () => fs.writeFileSync(outFile, JSON.stringify(results, null, 2));

async function timedRun(cmd, traced) {
  const env = traced ? tracedEnv(path.join("/tmp", `bench-${process.pid}.jsonl`), root) : { ...process.env };
  const res = await runCommand(root, cmd, env);
  return res;
}

if (!results.baseline) {
  const first = commits[0];
  const parent = git("rev-parse", first + "^");
  checkout(parent);
  log("baseline at", parent);
  const knownMs = get("--known-untraced-ms");
  const full = knownMs ? { ms: Number(knownMs), code: 1 } : await timedRun(`${vitest} run ${vflags} --reporter=dot ${scope}`, false);
  const fullTraced = await timedRun(`${vitest} run ${vflags} --reporter=dot ${scope}`, true);
  const tests = testsAt();
  const r = await rattle(root, tests.map(cmdFor), store, { jobs });
  results.baseline = {
    parent,
    tests: tests.length,
    fullUntracedMs: full.ms,
    fullUntracedExit: full.code,
    fullTracedMs: fullTraced.ms,
    fullTracedExit: fullTraced.code,
    perFileTracedWallMs: r.wallMs,
    perFileTracedSumMs: r.rows.reduce((s, x) => s + x.ms, 0),
    perFileFailures: r.rows.filter((x) => x.exit !== 0).map((x) => x.cmd.split(" ").pop()),
  };
  save();
}

for (const c of commits) {
  if (results.commits.some((x) => x.commit === c)) continue;
  const parent = git("rev-parse", c + "^");
  log("commit", c);
  checkout(parent);
  await rattle(root, testsAt().map(cmdFor), store, { jobs });
  checkout(c);
  const tests = testsAt();
  const testSet = new Set(tests);
  const cmds = tests.map(cmdFor);
  const sel = selectTests(soll, root, parent, testSet);
  const dry = await rattle(root, cmds, store, { jobs, dry: true });
  const trace = dry.rows.filter((x) => x.action === "run");
  const S = new Set(sel.selected);
  const T = new Set(trace.map((x) => x.cmd.split(" ").pop()));
  const missed = [...T].filter((t) => !S.has(t));
  const over = [...S].filter((t) => !T.has(t));
  const changedSrc = sel.changed.filter((f) => /\.(ts|tsx|js|jsx|mjs|cjs)$/.test(f));
  const reason = new Map();
  for (const f of changedSrc) {
    const j = spawnSync(soll, ["affected", "--changed", f], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
    try {
      for (const x of JSON.parse(j.stdout).data.files) {
        const p = typeof x === "string" ? x : x.path;
        if (S.has(p)) reason.set(p, [...(reason.get(p) ?? []), f]);
      }
    } catch {}
  }
  let softMs = 0;
  let softExit = null;
  if (sel.selected.length) {
    const r = await timedRun(`${vitest} run ${vflags} --reporter=dot ${sel.selected.join(" ")}`, false);
    softMs = r.ms;
    softExit = r.code;
  }
  const traceRun = await rattle(root, cmds, store, { jobs });
  let fullMs = null;
  let fullExit = null;
  if (fullEvery) {
    const r = await timedRun(`${vitest} run ${vflags} --reporter=dot ${scope}`, false);
    fullMs = r.ms;
    fullExit = r.code;
  }
  const failed = traceRun.rows.filter((x) => x.action === "run" && x.exit !== 0).map((x) => x.cmd.split(" ").pop());
  results.commits.push({
    commit: c,
    parent,
    subject: git("log", "-1", "--format=%s", c),
    changedFiles: sel.changed,
    testsInSuite: tests.length,
    sollSelected: [...S],
    traceRuns: [...T],
    union: [...new Set([...S, ...T])],
    staticMisses: missed.map((t) => ({ test: t, changedInputs: trace.find((x) => x.cmd.endsWith(" " + t)).changed })),
    staticOverSelections: over.map((t) => ({ test: t, viaChanged: reason.get(t) ?? [] })),
    sollErrors: sel.errors,
    wallMs: { full: fullMs, sollSubset: softMs, traceRulePerFileWall: traceRun.wallMs, traceRulePerFileSum: traceRun.rows.reduce((s, x) => s + x.ms, 0) },
    exits: { full: fullExit, sollSubset: softExit, traceRuleFailing: failed },
  });
  save();
}

const last = commits[commits.length - 1];
checkout(last);
log("audit at", last);
await rattle(root, testsAt().map(cmdFor), store, { jobs });
const files = sourceFiles(root, ignore).filter((f) => f.startsWith(scope + "/"));
const aff = await affectedClosure(soll, root, files, 3);
const audit = [];
for (const t of testsAt()) {
  const sp = storePath(store, cmdFor(t));
  if (!fs.existsSync(sp)) continue;
  audit.push(auditOne(t, JSON.parse(fs.readFileSync(sp, "utf8")), aff.get(t), inspectClosure(soll, root, t)));
}
results.audit = { at: last, tests: audit };
save();
void isTest;
results.peakRssMb = peakKb / 1024;
save();
clearInterval(memTimer);
