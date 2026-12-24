const fs = require("node:fs");
const fsp = require("node:fs/promises");
const nodeModule = require("node:module");
const path = require("node:path");
const { fileURLToPath } = require("node:url");
const vm = require("node:vm");
const { isInternalThread, threadId } = require("node:worker_threads");

const traceDir = process.env.SOLL_TRACE_DIR;

const isSupported = (version) => {
  const [major, minor, patch] = version.split(".").map((part) => Number.parseInt(part, 10));
  if (major === 22) return minor > 22 || (minor === 22 && patch >= 3);
  if (major === 24) return minor > 11 || (minor === 11 && patch >= 1);
  if (major === 25) return minor >= 1;
  return major >= 26;
};

const active = Boolean(traceDir) && !isInternalThread && !globalThis.__sollTraceInstalled;

if (active && !isSupported(process.versions.node)) {
  const message = `soll audit needs node >= 22.22.3 on 22, >= 24.11.1 on 24, >= 25.1.0 on 25, or >= 26.0.0; found ${process.version}`;
  const line = JSON.stringify({ pid: process.pid, kind: "unsupported", path: message });
  fs.appendFileSync(path.join(traceDir, `${process.pid}.jsonl`), `${line}\n`);
}

if (active && isSupported(process.versions.node)) {
  globalThis.__sollTraceInstalled = true;
  const pid = process.pid;
  const outFile = path.join(traceDir, `${pid}.jsonl`);
  const openSync = fs.openSync;
  const writeSync = fs.writeSync;
  let outFd = null;
  const seen = new Set();
  const tests = new Set();
  let markers = 0;
  let currentTest = null;

  try {
    const list = fs.readFileSync(path.join(traceDir, "tests.txt"), "utf8");
    for (const line of list.split("\n")) if (line) tests.add(line);
  } catch {}

  const absolute = (target) => {
    if (target instanceof URL) return target.protocol === "file:" ? fileURLToPath(target) : null;
    if (Buffer.isBuffer(target)) return path.resolve(target.toString());
    if (typeof target !== "string") return null;
    if (target.startsWith("file:")) return fileURLToPath(target);
    return path.resolve(target);
  };

  const write = (kind, file) => {
    outFd ??= openSync(outFile, "a");
    writeSync(outFd, `${JSON.stringify({ pid, tid: threadId, kind, path: file })}\n`);
  };

  const markTest = (file) => {
    if (!tests.has(file) || file === currentTest) return;
    currentTest = file;
    if (markers++ > 0) seen.clear();
    write("test", file);
  };

  const record = (kind, target) => {
    try {
      const file = absolute(target);
      if (file === null) return;
      if (kind === "module") markTest(file);
      const key = `${kind}\0${file}`;
      if (seen.has(key)) return;
      seen.add(key);
      write(kind, file);
    } catch {}
  };

  const canRead = (flags) => {
    if (typeof flags === "function" || flags === undefined || flags === null) return true;
    if (typeof flags === "number") return (flags & 3) !== fs.constants.O_WRONLY;
    if (typeof flags === "string") return flags.includes("r") || flags.includes("+");
    return true;
  };

  const wrap = (owner, name, kind, accepts = () => true) => {
    const original = owner[name];
    if (typeof original !== "function") return;
    owner[name] = function (target, ...rest) {
      if (accepts(...rest)) record(kind, target);
      return original.call(this, target, ...rest);
    };
  };

  const streamCanRead = (options) => canRead(typeof options === "object" ? options?.flags : undefined);

  for (const owner of [fs, fsp]) {
    wrap(owner, "readFile", "read");
    wrap(owner, "readdir", "readdir");
    wrap(owner, "open", "read", canRead);
  }
  wrap(fs, "readFileSync", "read");
  wrap(fs, "readdirSync", "readdir");
  wrap(fs, "openSync", "read", canRead);
  wrap(fs, "createReadStream", "read", streamCanRead);
  wrap(fs, "openAsBlob", "read");
  nodeModule.syncBuiltinESMExports();

  const runInThisContext = vm.runInThisContext;
  vm.runInThisContext = function (code, options) {
    const filename = typeof options === "string" ? options : options?.filename;
    if (typeof filename === "string" && path.isAbsolute(filename)) record("module", filename.split("?")[0]);
    return runInThisContext.call(this, code, options);
  };

  const loadEnvFile = process.loadEnvFile;
  if (typeof loadEnvFile === "function") {
    process.loadEnvFile = function (target = ".env") {
      record("read", target);
      return loadEnvFile.call(this, target);
    };
  }

  const envFileFlags = ["--env-file", "--env-file-if-exists"];
  process.execArgv.forEach((argument, index, argv) => {
    for (const flag of envFileFlags) {
      if (argument === flag) record("read", argv[index + 1]);
      if (argument.startsWith(`${flag}=`)) record("read", argument.slice(flag.length + 1));
    }
  });

  if (typeof nodeModule.registerHooks === "function") {
    nodeModule.registerHooks({
      load(url, context, nextLoad) {
        if (url.startsWith("file:")) record("module", url);
        return nextLoad(url, context);
      },
    });
  }
}
