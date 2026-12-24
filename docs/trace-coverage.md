# Trace coverage

The tracer at `crates/cli/src/tracer.mjs` records only the operations that it wraps. A read that the tracer does not see is missing from the `soll audit` report.

The tests in `crates/cli/tests/tracer_probe_tests.rs` run one probe for each row. Each probe of an untraced row also runs with a positive control: the same probe plus an `fs.readFileSync` of the same file. A probe fails when its row stops being true. Change the row when that happens.

The trace format is documented on `soll_cli::trace_audit::TraceRecord`.

| Operation | Traced | Reason |
|---|---|---|
| `readFile`, `readFileSync`, `fs.promises.readFile` | yes, as `read` | The tracer wraps each call. |
| `createReadStream` | yes, as `read` | The tracer wraps the call. |
| `open`, `openSync`, `fs.promises.open` with flags that can read: `r`, `rs`, `r+`, `w+`, `a+`, `O_RDWR`, `O_RDONLY`, no flags, or a callback in place of the flags | yes, as `read` | The tracer wraps each call. A file that is opened with `w+` or `a+` can be read. |
| `open`, `openSync` with write-only flags: `w`, `wx`, `a`, `ax`, `as`, `O_WRONLY` | no, by design | The file is not read. |
| `readdir`, `readdirSync`, `fs.promises.readdir` | yes, as `readdir` | The tracer wraps each call. |
| ESM and CommonJS module loads | yes, as `module` | `module.registerHooks` reports each load. It needs node 22.15 or 23.5 and later. `soll audit` refuses an older node. |
| Worker thread that runs a file | yes | The worker loads the preload through `NODE_OPTIONS`. |
| Worker thread that runs code with `eval: true` | no | The probe records no read. The cause is not determined. |
| `readSync` or `readFileSync` on a descriptor from a traced `open` | the path is recorded at the `open` | The descriptor call has no path. |
| Read on a descriptor that a parent process opened and passed on | no | No traced `open` gives the path. |
| Non-Node child process | no | Only a Node process loads the preload. |
| Native code, for example `node:sqlite` | no | Native code opens the file without the wrapped calls. |
| `copyFile`, `copyFileSync`, `cp`, `cpSync` and the `fs.promises` forms | no | The probes record no read of the source. |
| `package.json` that module resolution reads | no | Node reads the file inside the resolver. An explicit read of the file is recorded. |
