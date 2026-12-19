import fs from "node:fs";
import fsp from "node:fs/promises";
import module, { syncBuiltinESMExports } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const out = process.env.SOLL_TRACE_FILE;
const root = process.env.SOLL_TRACE_ROOT ? path.resolve(process.env.SOLL_TRACE_ROOT) : process.cwd();

if (out && !globalThis.__sollTraceInstalled) {
  globalThis.__sollTraceInstalled = true;
  const pid = process.pid;
  const seen = new Set();
  const realAppend = fs.appendFileSync.bind(fs);

  const toPath = (p) => {
    if (p instanceof URL) return p.protocol === "file:" ? fileURLToPath(p) : null;
    if (typeof p === "string") return p.startsWith("file://") ? fileURLToPath(p) : p;
    if (Buffer.isBuffer(p)) return p.toString();
    return null;
  };

  const record = (kind, p) => {
    try {
      const s = toPath(p);
      if (!s) return;
      const abs = path.resolve(s);
      if (abs !== root && !abs.startsWith(root + path.sep)) return;
      const key = kind + "\0" + abs;
      if (seen.has(key)) return;
      seen.add(key);
      realAppend(out, JSON.stringify({ pid, kind, path: abs }) + "\n");
    } catch {}
  };

  const wrapSync = (obj, name, kind) => {
    const orig = obj[name];
    if (typeof orig !== "function") return;
    obj[name] = function (p, ...rest) {
      record(kind, p);
      return orig.call(this, p, ...rest);
    };
  };

  const wrapCb = (obj, name, kind) => {
    const orig = obj[name];
    if (typeof orig !== "function") return;
    obj[name] = function (p, ...rest) {
      record(kind, p);
      return orig.call(this, p, ...rest);
    };
  };

  const wrapPromise = (name, kind) => {
    const orig = fsp[name];
    if (typeof orig !== "function") return;
    fsp[name] = function (p, ...rest) {
      record(kind, p);
      return orig.call(this, p, ...rest);
    };
  };

  const readSync = ["readFileSync"];
  const probeSync = ["statSync", "lstatSync", "existsSync", "accessSync"];
  const listSync = ["readdirSync"];
  for (const n of readSync) wrapSync(fs, n, "read");
  for (const n of probeSync) wrapSync(fs, n, "stat");
  for (const n of listSync) wrapSync(fs, n, "readdir");
  wrapCb(fs, "readFile", "read");
  for (const n of ["stat", "lstat", "exists", "access"]) wrapCb(fs, n, "stat");
  wrapCb(fs, "readdir", "readdir");
  const wrapOpen = (obj, name) => {
    const orig = obj[name];
    if (typeof orig !== "function") return;
    obj[name] = function (p, flags, ...rest) {
      if (flags === undefined || flags === "r" || flags === "rs" || flags === fs.constants.O_RDONLY) record("read", p);
      return orig.call(this, p, flags, ...rest);
    };
  };
  wrapOpen(fs, "openSync");
  wrapOpen(fs, "open");
  wrapOpen(fsp, "open");
  wrapSync(fs, "createReadStream", "read");
  wrapPromise("readFile", "read");
  for (const n of ["stat", "lstat", "access"]) wrapPromise(n, "stat");
  wrapPromise("readdir", "readdir");
  if (fs.exists && fs.exists[Symbol.for("nodejs.util.promisify.custom")]) {
    const orig = fs.exists[Symbol.for("nodejs.util.promisify.custom")];
    fs.exists[Symbol.for("nodejs.util.promisify.custom")] = function (p) {
      record("stat", p);
      return orig.call(this, p);
    };
  }
  syncBuiltinESMExports();

  if (typeof module.registerHooks === "function") {
    module.registerHooks({
      load(url, context, nextLoad) {
        if (url.startsWith("file:")) record("module", url);
        return nextLoad(url, context);
      },
    });
  }
}
