import { spawn, spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const tracerPath = path.join(here, "tracer.mjs");

export const sha = (buf) => crypto.createHash("sha256").update(buf).digest("hex");

export function hashPath(abs, kind) {
  let st;
  try {
    st = fs.statSync(abs);
  } catch {
    return "absent";
  }
  if (kind === "readdir") {
    if (!st.isDirectory()) return "notdir";
    return sha(fs.readdirSync(abs).sort().join("\n"));
  }
  if (kind === "stat") return st.isDirectory() ? "dir" : "file";
  if (st.isDirectory()) return "dir";
  return sha(fs.readFileSync(abs));
}

export function parseTrace(file, root) {
  const files = new Map();
  const nodeModules = new Set();
  if (!fs.existsSync(file)) return { files, nodeModules, pids: new Set() };
  const pids = new Set();
  for (const line of fs.readFileSync(file, "utf8").split("\n")) {
    if (!line) continue;
    let r;
    try {
      r = JSON.parse(line);
    } catch {
      continue;
    }
    pids.add(r.pid);
    const rel = path.relative(root, r.path);
    if (rel.split(path.sep).includes("node_modules")) {
      nodeModules.add(r.kind + "\0" + rel);
      continue;
    }
    if (/\.timestamp-\d+/.test(rel) || rel.split(path.sep).includes(".git")) continue;
    const kinds = files.get(rel) ?? new Set();
    kinds.add(r.kind);
    files.set(rel, kinds);
  }
  return { files, nodeModules, pids };
}

function strongest(kinds) {
  if (kinds.has("module") || kinds.has("read")) return "read";
  if (kinds.has("readdir")) return "readdir";
  return "stat";
}

export function extraInputs(root) {
  const out = [];
  for (const f of ["pnpm-lock.yaml", "package-lock.json", "yarn.lock", "bun.lock"]) {
    if (fs.existsSync(path.join(root, f))) out.push(f);
  }
  return out;
}

export function currentChanged(root, entry) {
  const changed = [];
  for (const [rel, rec] of Object.entries(entry.inputs)) {
    const now = hashPath(path.join(root, rel), rec.kind);
    if (now !== rec.hash) changed.push(rel);
  }
  return changed;
}

export function runCommand(root, cmd, env) {
  return new Promise((resolve) => {
    const t0 = process.hrtime.bigint();
    const child = spawn("bash", ["-c", cmd], { cwd: root, env, stdio: ["ignore", "pipe", "pipe"] });
    let output = "";
    child.stdout.on("data", (d) => (output += d));
    child.stderr.on("data", (d) => (output += d));
    child.on("close", (code) => resolve({ code: code ?? -1, ms: Number(process.hrtime.bigint() - t0) / 1e6, output }));
  });
}

export function tracedEnv(traceFile, root) {
  const nodeOptions = `${process.env.NODE_OPTIONS ?? ""} --import=${tracerPath}`.trim();
  return { ...process.env, NODE_OPTIONS: nodeOptions, SOLL_TRACE_FILE: traceFile, SOLL_TRACE_ROOT: root };
}

export async function runTraced(root, cmd, traceFile) {
  fs.rmSync(traceFile, { force: true });
  const res = await runCommand(root, cmd, tracedEnv(traceFile, root));
  return res;
}

export function buildEntry(root, cmd, traceFile, res) {
  const { files, nodeModules, pids } = parseTrace(traceFile, root);
  const inputs = {};
  for (const [rel, kinds] of files) {
    const kind = strongest(kinds);
    inputs[rel] = { kind, hash: hashPath(path.join(root, rel), kind) };
  }
  for (const rel of extraInputs(root)) {
    inputs[rel] = { kind: "read", hash: hashPath(path.join(root, rel), "read") };
  }
  return {
    cmd,
    exit: res.code,
    ms: res.ms,
    inputs,
    nodeModulesReads: nodeModules.size,
    pids: pids.size,
  };
}

export function storePath(storeDir, cmd) {
  return path.join(storeDir, sha(cmd).slice(0, 16) + ".json");
}

export async function pool(items, n, fn) {
  const results = new Array(items.length);
  let i = 0;
  await Promise.all(
    Array.from({ length: n }, async () => {
      while (i < items.length) {
        const k = i++;
        results[k] = await fn(items[k], k);
      }
    }),
  );
  return results;
}

export async function rattle(root, commands, storeDir, opts = {}) {
  const jobs = opts.jobs ?? 1;
  const dry = opts.dry ?? false;
  fs.mkdirSync(storeDir, { recursive: true });
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rattle-"));
  const t0 = Date.now();
  const rows = await pool(commands, jobs, async (cmd, k) => {
    const sp = storePath(storeDir, cmd);
    const prior = fs.existsSync(sp) ? JSON.parse(fs.readFileSync(sp, "utf8")) : null;
    if (prior) {
      const changed = currentChanged(root, prior);
      if (changed.length === 0) return { cmd, action: "skip", ms: 0, exit: prior.exit, changed };
      if (dry) return { cmd, action: "run", ms: 0, exit: null, changed };
      const traceFile = path.join(tmp, `${k}.jsonl`);
      const res = await runTraced(root, cmd, traceFile);
      fs.writeFileSync(sp, JSON.stringify(buildEntry(root, cmd, traceFile, res)));
      return { cmd, action: "run", ms: res.ms, exit: res.code, changed };
    }
    if (dry) return { cmd, action: "run", ms: 0, exit: null, changed: ["<no trace>"] };
    const traceFile = path.join(tmp, `${k}.jsonl`);
    const res = await runTraced(root, cmd, traceFile);
    fs.writeFileSync(sp, JSON.stringify(buildEntry(root, cmd, traceFile, res)));
    return { cmd, action: "run", ms: res.ms, exit: res.code, changed: ["<no trace>"] };
  });
  fs.rmSync(tmp, { recursive: true, force: true });
  return { rows, wallMs: Date.now() - t0 };
}

export function listTests(root, patterns) {
  const r = spawnSync("git", ["ls-files", ...patterns], { cwd: root, encoding: "utf8" });
  return r.stdout.split("\n").filter(Boolean);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const get = (flag, def) => {
    const i = args.indexOf(flag);
    return i >= 0 ? args[i + 1] : def;
  };
  const root = path.resolve(get("--root", process.cwd()));
  const store = path.resolve(get("--store", path.join(root, ".rattle-store")));
  const cmdFile = get("--commands");
  const jobs = Number(get("--jobs", "1"));
  const dry = args.includes("--dry");
  const commands = fs.readFileSync(cmdFile, "utf8").split("\n").filter(Boolean);
  const { rows, wallMs } = await rattle(root, commands, store, { jobs, dry });
  console.log(JSON.stringify({ wallMs, rows }, null, 2));
}
