import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { pool, storePath } from "./runner.mjs";

const CODE = /\.(ts|tsx|js|jsx|mjs|cjs|mts|cts)$/;
const TEST = /\.(test|spec)\.(ts|tsx|js|jsx|mjs|cjs|mts|cts)$/;

export const isTest = (f) => TEST.test(f);

function sollJson(soll, root, args) {
  const r = spawnSync(soll, args, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  try {
    return JSON.parse(r.stdout);
  } catch {
    return null;
  }
}

export function sourceFiles(root, ignore = []) {
  const out = execFileSync("git", ["ls-files"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  return out
    .split("\n")
    .filter((f) => CODE.test(f) && !f.endsWith(".d.ts") && !ignore.some((p) => f.startsWith(p)));
}

export async function affectedClosure(soll, root, files, jobs) {
  const byTest = new Map();
  await pool(files, jobs, async (f) => {
    const j = sollJson(soll, root, ["affected", "--changed", f]);
    if (!j?.ok) return;
    for (const x of j.data.files) {
      const p = typeof x === "string" ? x : x.path;
      if (isTest(p)) {
        const s = byTest.get(p) ?? new Set();
        s.add(f);
        byTest.set(p, s);
      }
    }
  });
  return byTest;
}

export function inspectClosure(soll, root, test) {
  const j = sollJson(soll, root, ["inspect", test]);
  if (!j?.ok) return null;
  return new Set(j.data.nodes.map((n) => n.path));
}

export function selectTests(soll, root, base, testSet) {
  const j = sollJson(soll, root, ["affected", "--base", base]);
  if (!j?.ok) return null;
  const files = j.data.files.map((x) => (typeof x === "string" ? x : x.path));
  return { selected: files.filter((f) => testSet.has(f)), changed: j.data.changedFiles.map((x) => x.path), errors: j.errors };
}

export function auditOne(test, entry, affClosure, inspClosure) {
  const traced = Object.entries(entry.inputs)
    .filter(([, v]) => v.kind === "read")
    .map(([k]) => k)
    .filter((k) => CODE.test(k) && !k.endsWith(".d.ts"));
  const tracedSet = new Set(traced);
  const aff = new Set([...(affClosure ?? []), test]);
  const insp = inspClosure ?? new Set();
  const missesAffected = traced.filter((f) => !aff.has(f) && f !== test);
  const missesInspect = traced.filter((f) => !insp.has(f) && f !== test);
  const overAffected = [...aff].filter((f) => !tracedSet.has(f));
  const overInspect = [...insp].filter((f) => CODE.test(f) && !tracedSet.has(f));
  const inspectOnlyDropped = traced.filter((f) => insp.has(f) && !aff.has(f) && f !== test);
  return { test, traced: traced.length, missesAffected, missesInspect, overAffected, overInspect, filteredByBarrel: inspectOnlyDropped };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const get = (flag, def) => {
    const i = args.indexOf(flag);
    return i >= 0 ? args[i + 1] : def;
  };
  const root = path.resolve(get("--root", process.cwd()));
  const store = path.resolve(get("--store"));
  const soll = path.resolve(get("--soll"));
  const cmdFile = get("--commands");
  const jobs = Number(get("--jobs", "8"));
  const ignore = (get("--ignore", "") || "").split(",").filter(Boolean);
  const commands = fs.readFileSync(cmdFile, "utf8").split("\n").filter(Boolean);
  const files = sourceFiles(root, ignore);
  const aff = await affectedClosure(soll, root, files, jobs);
  const rows = [];
  for (const cmd of commands) {
    const test = cmd.trim().split(/\s+/).pop();
    const sp = storePath(store, cmd);
    if (!fs.existsSync(sp)) continue;
    const entry = JSON.parse(fs.readFileSync(sp, "utf8"));
    rows.push(auditOne(test, entry, aff.get(test), inspectClosure(soll, root, test)));
  }
  console.log(JSON.stringify(rows, null, 2));
}
