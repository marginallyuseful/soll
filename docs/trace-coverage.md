# Trace coverage probes

The Node preload records only the operations that it intercepts. A missing record can make a cached test result unsafe to reuse.

These probes test the product tracer at `crates/cli/src/tracer.mjs`. Run them again when that tracer changes.

The tracer writes one JSONL file per process under `SOLL_TRACE_DIR`. The report filters the files to the fixture path. It replaces that path with `<fixture>` and omits the process ID. Other trace records are not shown.

## Setup

Run these commands from the repository root. Use a Node version that supports `node:sqlite`.

```sh
set -e
node --version
sw_vers
TRACER="$(pwd)/crates/cli/src/tracer.mjs"
WORK=$(mktemp -d)
printf 'fixture contents\n' > "$WORK/fixture.txt"
cat > "$WORK/show.mjs" <<'NODE'
import fs from 'node:fs';
import path from 'node:path';
const dir = process.argv[2];
const records = fs.readdirSync(dir).filter((name) => name.endsWith('.jsonl')).sort().flatMap((name) => fs.readFileSync(path.join(dir, name), 'utf8').trim().split('\n').filter(Boolean).map(JSON.parse)).filter((entry) => entry.path === process.argv[3]);
if (records.length === 0) console.log('(no fixture records)');
for (const entry of records) console.log(JSON.stringify({kind: entry.kind, path: '<fixture>'}));
NODE
trace() {
  TRACE_DIR=$(mktemp -d "$WORK/trace.XXXXXX")
  CONTROL="$3" SOLL_TRACE_ROOT="$WORK" SOLL_TRACE_DIR="$TRACE_DIR" \
    NODE_OPTIONS="--import=$TRACER" \
    node --no-warnings "$WORK/$1.mjs" "${4:-}"
  node "$WORK/show.mjs" "$TRACE_DIR" "$WORK/$2"
}
```

On the test Mac, the version commands printed:

```text
v24.13.0
ProductName:		macOS
ProductVersion:		26.7.4
BuildVersion:		25G429
```

Each operation runs with and without a positive control. The control adds `fs.readFileSync` of the same fixture. Each run starts with an empty trace directory.

## Non-Node child process

The preload does not record file reads by a non-Node child process.

```sh
cat > "$WORK/child.mjs" <<'NODE'
import fs from 'node:fs';
import { spawnSync } from 'node:child_process';
const file = process.env.SOLL_TRACE_ROOT + '/fixture.txt';
const child = spawnSync('/bin/cat', [file], { encoding: 'utf8' });
if (child.status !== 0) throw new Error(child.stderr);
process.stdout.write('child: ' + child.stdout);
if (process.env.CONTROL === '1') fs.readFileSync(file);
NODE
```

```sh
trace child fixture.txt 0
trace child fixture.txt 1
```

```text
child: fixture contents
(no fixture records)
child: fixture contents
{"kind":"read","path":"<fixture>"}
```

## Native code

The preload does not record the SQLite database read through native code.

```sh
node --no-warnings --input-type=module - "$WORK/fixture.sqlite" <<'NODE'
import { DatabaseSync } from 'node:sqlite';
const db = new DatabaseSync(process.argv[2]);
db.exec("CREATE TABLE items (value TEXT); INSERT INTO items VALUES ('fixture contents');");
db.close();
NODE
```

```sh
cat > "$WORK/sqlite.mjs" <<'NODE'
import fs from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
const file = process.env.SOLL_TRACE_ROOT + '/fixture.sqlite';
const db = new DatabaseSync(file, { readOnly: true });
console.log('sqlite:', db.prepare('SELECT value FROM items').get().value);
db.close();
if (process.env.CONTROL === '1') fs.readFileSync(file);
NODE
```

```sh
trace sqlite fixture.sqlite 0
trace sqlite fixture.sqlite 1
```

```text
sqlite: fixture contents
(no fixture records)
sqlite: fixture contents
{"kind":"read","path":"<fixture>"}
```

## File descriptor reads

A read through a descriptor is missed when its open uses the `r+` flag.

```sh
cat > "$WORK/fd.mjs" <<'NODE'
import fs from 'node:fs';
const file = process.env.SOLL_TRACE_ROOT + '/fixture.txt';
const fd = fs.openSync(file, process.argv[2]);
const data = Buffer.alloc(64);
const n = fs.readSync(fd, data, 0, data.length, 0);
fs.closeSync(fd);
process.stdout.write('fd: ' + data.subarray(0, n).toString());
if (process.env.CONTROL === '1') fs.readFileSync(file);
NODE
```

```sh
trace fd fixture.txt 0 r+
trace fd fixture.txt 1 r+
trace fd fixture.txt 0 r
```

```text
fd: fixture contents
(no fixture records)
fd: fixture contents
{"kind":"read","path":"<fixture>"}
fd: fixture contents
{"kind":"read","path":"<fixture>"}
```

The last run uses `r`. The tracer records that path at `openSync`, not at `readSync`. A descriptor obtained outside the traced open is also not identified by `readSync` alone.

## File copies

`copyFileSync` does not record the source read in this probe.

```sh
cat > "$WORK/copy.mjs" <<'NODE'
import fs from 'node:fs';
const file = process.env.SOLL_TRACE_ROOT + '/fixture.txt';
const target = process.env.SOLL_TRACE_ROOT + '/copy.txt';
if (process.argv[2] === 'copyFileSync') fs.copyFileSync(file, target);
else fs.cpSync(file, target);
console.log(process.argv[2] + ': ' + fs.readFileSync(target, 'utf8').trim());
if (process.env.CONTROL === '1') fs.readFileSync(file);
NODE
```

```sh
trace copy fixture.txt 0 copyFileSync
trace copy fixture.txt 1 copyFileSync
trace copy fixture.txt 0 cpSync
trace copy fixture.txt 1 cpSync
```

```text
copyFileSync: fixture contents
(no fixture records)
copyFileSync: fixture contents
{"kind":"read","path":"<fixture>"}
cpSync: fixture contents
(no fixture records)
cpSync: fixture contents
{"kind":"read","path":"<fixture>"}
```

In this run, `cpSync` does not record a source read. The output confirms that each copy contains the fixture bytes.

## Worker threads

The tested worker inherits the preload and records its fixture read.

```sh
cat > "$WORK/worker-child.mjs" <<'NODE'
import fs from 'node:fs';
import { threadId } from 'node:worker_threads';
process.stdout.write('worker ' + threadId + ': ' + fs.readFileSync(process.env.SOLL_TRACE_ROOT + '/fixture.txt', 'utf8'));
NODE
```

```sh
cat > "$WORK/worker.mjs" <<'NODE'
import fs from 'node:fs';
import { Worker } from 'node:worker_threads';
const worker = new Worker(new URL('./worker-child.mjs', import.meta.url));
await new Promise((resolve, reject) => {
  worker.on('error', reject);
  worker.on('exit', (code) => code === 0 ? resolve() : reject(new Error('worker exit ' + code)));
});
if (process.env.CONTROL === '1') fs.readFileSync(process.env.SOLL_TRACE_ROOT + '/fixture.txt');
NODE
```

```sh
trace worker fixture.txt 0
trace worker fixture.txt 1
```

```text
worker 1: fixture contents
{"kind":"read","path":"<fixture>"}
worker 1: fixture contents
{"kind":"read","path":"<fixture>"}
{"kind":"read","path":"<fixture>"}
```

The first read record comes from the worker. In the control run, the main thread adds the second record. This result does not prove coverage for every worker configuration or read API.

## macOS SIP-protected processes

The system shell removes `DYLD_INSERT_LIBRARIES`, so a DYLD interposer cannot trace its reads this way.

```sh
cat > "$WORK/sip.mjs" <<'NODE'
import fs from 'node:fs';
import { spawnSync } from 'node:child_process';
const file = process.env.SOLL_TRACE_ROOT + '/fixture.txt';
const env = { ...process.env, DYLD_INSERT_LIBRARIES: '/usr/lib/libSystem.B.dylib' };
const node = spawnSync(process.execPath, ['-p', 'process.env.DYLD_INSERT_LIBRARIES || "<unset>"'], { encoding: 'utf8', env });
if (node.status !== 0) throw new Error(node.stderr);
console.log('node DYLD=' + node.stdout.trim());
const child = spawnSync('/bin/sh', ['-c', 'printf "sh DYLD=%s\n" "$DYLD_INSERT_LIBRARIES"; /bin/cat "$1"', 'sh', file], { encoding: 'utf8', env });
if (child.status !== 0) throw new Error(child.stderr);
process.stdout.write(child.stdout);
if (process.env.CONTROL === '1') fs.readFileSync(file);
NODE
```

```sh
trace sip fixture.txt 0
trace sip fixture.txt 1
```

```text
node DYLD=/usr/lib/libSystem.B.dylib
sh DYLD=
fixture contents
(no fixture records)
node DYLD=/usr/lib/libSystem.B.dylib
sh DYLD=
fixture contents
{"kind":"read","path":"<fixture>"}
```

The Node child retains the variable, but `/bin/sh` receives it empty. The shell runs `/bin/cat` on the fixture. The trace control is the parent Node process reading that same fixture. The probe tests environment propagation, not an actual interposer.

## Module resolution limits

Node package resolution reads `package.json` internally. The tracer does not record those reads. Explicit reads through the instrumented file APIs are recorded.

The tracer records module loads through `module.registerHooks`. Node 22 added this API in 22.15.0. Node 23 added it in 23.5.0. Earlier versions in each line record no module loads.

## Tool choices

Add an interposer or system tracing tool only when an audit shows a gap. An interposer covers only calls and processes that it can intercept. On Linux, `strace -f` can trace system calls across a process tree; `LD_PRELOAD` can interpose dynamically linked calls. Linux was not tested here. On macOS, SIP can block DYLD injection into protected executables. System-wide tools such as `fs_usage` require elevated privileges.

| Gap or check | Result on macOS 26.7.4, Node v24.13.0 | Tool that could close the gap |
|---|---|---|
| Non-Node child | No fixture record | DYLD interposer such as fsatrace for eligible processes; Linux `strace -f` or `LD_PRELOAD` |
| Native SQLite read | No fixture record | DYLD interposer for intercepted calls; Linux `strace -f` or `LD_PRELOAD` |
| Descriptor opened with `r+` | No fixture record; `r` is recorded at open | DYLD interposer for intercepted calls; Linux `strace -f` or `LD_PRELOAD` |
| `copyFileSync` | No source fixture record | DYLD interposer for intercepted calls; Linux `strace -f` or `LD_PRELOAD` |
| `cpSync` | No source fixture record | DYLD interposer for intercepted calls; Linux `strace -f` or `LD_PRELOAD` |
| Worker preload | Worker fixture read recorded | No additional tool indicated by this probe |
| SIP-protected shell | DYLD variable removed; child fixture read not recorded | Elevated system tracing on macOS, such as `fs_usage`; Linux `strace -f` |
