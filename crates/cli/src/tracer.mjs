import fs from "node:fs";
import fsp from "node:fs/promises";
import module, { syncBuiltinESMExports } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const traceDir = process.env.SOLL_TRACE_DIR;

if (traceDir && !globalThis.__sollTraceInstalled) {
  globalThis.__sollTraceInstalled = true;
  const pid = process.pid;
  const outFile = path.join(traceDir, `${pid}.jsonl`);
  const append = fs.appendFileSync.bind(fs);
  const seen = new Set();

  const absolute = (target) => {
    if (target instanceof URL) return target.protocol === "file:" ? fileURLToPath(target) : null;
    if (Buffer.isBuffer(target)) return path.resolve(target.toString());
    if (typeof target !== "string") return null;
    if (target.startsWith("file:")) return fileURLToPath(target);
    return path.resolve(target);
  };

  const record = (kind, target) => {
    try {
      const file = absolute(target);
      if (file === null) return;
      const key = `${kind}\0${file}`;
      if (seen.has(key)) return;
      seen.add(key);
      append(outFile, `${JSON.stringify({ pid, kind, path: file })}\n`);
    } catch {}
  };

  const readsOnly = (flags) => {
    if (flags === undefined || flags === null) return true;
    if (typeof flags === "number") return (flags & 3) === fs.constants.O_RDONLY;
    return flags === "r" || flags === "rs" || flags === "sr";
  };

  const wrap = (owner, name, kind, accepts = () => true) => {
    const original = owner[name];
    if (typeof original !== "function") return;
    owner[name] = function (target, ...rest) {
      if (accepts(...rest)) record(kind, target);
      return original.call(this, target, ...rest);
    };
  };

  const streamReadsOnly = (options) => readsOnly(typeof options === "object" ? options?.flags : undefined);

  for (const owner of [fs, fsp]) {
    wrap(owner, "readFile", "read");
    wrap(owner, "readdir", "readdir");
    wrap(owner, "open", "read", readsOnly);
  }
  wrap(fs, "readFileSync", "read");
  wrap(fs, "readdirSync", "readdir");
  wrap(fs, "openSync", "read", readsOnly);
  wrap(fs, "createReadStream", "read", streamReadsOnly);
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
