# Trace coverage

The tracer at `crates/cli/src/tracer.cjs` records only the operations that it wraps. A read that the tracer does not see is missing from the `soll audit` report.

The tests in `crates/cli/tests/tracer_probe_tests.rs` run one probe for each row. Each probe of an untraced row also runs with a positive control: the same probe plus an `fs.readFileSync` of the same file. A probe fails when its row stops being true. Change the row when that happens.

The trace format is documented on `soll_cli::trace_audit::TraceRecord`.

| Operation | Traced | Reason |
|---|---|---|
| `readFile`, `readFileSync`, `fs.promises.readFile` | yes, as `read` | The tracer wraps each call. |
| `createReadStream` | yes, as `read` | The tracer wraps the call. |
| `fs.openAsBlob` | yes, as `read` | The tracer wraps the call. |
| `process.loadEnvFile` | yes, as `read` | The tracer wraps the call. A call without an argument records `.env` in the working directory. |
| `node --env-file=<path>` and `--env-file-if-exists=<path>`, also with the path as the next argument | yes, as `read` | Node reads the file before it loads a preload. The tracer reads the flags from `process.execArgv` and records the path at startup. Node refuses these flags in `NODE_OPTIONS`. |
| `open`, `openSync`, `fs.promises.open` with flags that can read: `r`, `rs`, `r+`, `w+`, `a+`, `O_RDWR`, `O_RDONLY`, no flags, or a callback in place of the flags | yes, as `read` | The tracer wraps each call. A file that is opened with `w+` or `a+` can be read. |
| `open`, `openSync` with write-only flags: `w`, `wx`, `a`, `ax`, `as`, `O_WRONLY` | no, by design | The file is not read. |
| `readdir`, `readdirSync`, `fs.promises.readdir` | yes, as `readdir` | The tracer wraps each call. |
| `globSync`, `glob`, `fs.promises.glob` | yes, as `readdir` of each directory that the glob lists | The glob implementation calls the wrapped `readdir`. The probes ran on node 24.13.0. A glob records no `read` of a match. |
| `opendir`, `opendirSync`, `fs.promises.opendir` | no | The tracer does not wrap them. The probes record no listing, and a `readdirSync` control records one. |
| `readFileSync`, `fs.promises.readFile` and `readFile` on a file that does not exist | yes, as `read`, before the call runs | The tracer records the path at the call and does not see the result. A file that a later change creates at the path changes the run, so the path is a dependency. The report lists it as a miss when the path is outside the static closure. |
| ESM and CommonJS module loads | yes, as `module` | `module.registerHooks` reports each load. `soll audit` refuses a Node that breaks the traced test, see [Node versions](#node-versions). |
| Read through a workspace symlink, for example `node_modules/lib` that links to `packages/lib` | yes, at the real path | The report maps the real path of the file and applies the `node_modules` rule to the traced path, so the report lists the file in the package. A symlink that leads outside the repository keeps its traced path. |
| Read of a symlink inside the repository, for example `src/active.json` that links to `src/variant-a.json` | yes, at the traced path and at the real path | The report lists both paths. A change of the link or of its target changes the run. |
| Worker thread that runs a file, with the default `env` | yes | The worker loads the preload through `NODE_OPTIONS`. |
| Worker thread with its own `env` that has no `SOLL_TRACE_DIR`, for example `new Worker(file, { env: {} })` | no | The worker is untraced when its `env` has no `SOLL_TRACE_DIR`. A worker with an `env` of `{}`, `{ FOO: 1 }` or only `NODE_OPTIONS` is untraced. A worker with `{ ...process.env, FOO: 1 }` or with only `SOLL_TRACE_DIR` is traced. `soll audit` exits 0 when another process traced the test file, and the reads of the worker are missing from the report. |
| Preload of the command: `--require`, `--import`, or `--require` in `NODE_OPTIONS` | yes | The tracer loads with `--require` and runs before each preload. Node runs every `--require` before any `--import`. |
| Worker thread that runs code with `eval: true` | yes | The worker loads the preload through `NODE_OPTIONS` before the eval code runs. |
| `readSync` or `readFileSync` on a descriptor from a traced `open` | the path is recorded at the `open` | The descriptor call has no path. |
| Read on a descriptor that a parent process opened and passed on | no | No traced `open` gives the path. |
| Non-Node child process | no | Only a Node process loads the preload. |
| Node child process that the test starts with an `env` that replaces `NODE_OPTIONS`, for example `{ ...process.env, NODE_OPTIONS: '--no-warnings' }` | no | The child does not load the preload and does not pass the version check. `soll audit` exits 0 when another process traced the test file, and the reads of the child are missing from the report. A child that appends to `NODE_OPTIONS`, for example `` `${process.env.NODE_OPTIONS} --no-warnings` ``, is traced. |
| Thread of a `module.register` loader | no | The tracer does not run in internal threads (`isInternalThread` in `tracer.cjs`). A read in a `load` or `resolve` hook of the loader is missing from the report. The load of the loader module itself is also missing from the report. The tracer does not change this yet. |
| Native code, for example `node:sqlite` | no | Native code opens the file without the wrapped calls. |
| `copyFile`, `copyFileSync`, `cp`, `cpSync` and the `fs.promises` forms | no | The probes record no read of the source. |
| `package.json` that module resolution reads | no | Node reads the file inside the resolver. An explicit read of the file is recorded. |
| `existsSync`, `fs.exists` | no | The tracer does not wrap them. The probe records no read, and a `readFileSync` control records one. |
| `statSync`, `lstatSync`, `stat`, `lstat`, `fs.promises.stat`, `fs.promises.lstat` | no | The tracer does not wrap them. The probes record no read, and a `readFileSync` control records one. |
| `accessSync`, `access`, `fs.promises.access` | no | The tracer does not wrap them. The probes record no read, and a `readFileSync` control records one. |

## Node versions

`soll audit` refuses a Node release on which the tracer cannot trace the test. The tracer checks `process.versions.node` in each Node process that starts. The rule is at the top of `crates/cli/src/tracer.cjs`. The error text of `soll audit` states the accepted versions. A refused node can be on the `PATH`, at an absolute path, or a child of the command.

Two more checks run on the trace. Each exits non-zero:

- A run without a module record prints `no module loads were traced`.
- A run without a module or read record of the test file prints `no module or read record of the test file <path>`. A traced parent process, for example `npm`, gives module records, but a child that replaces `NODE_OPTIONS` does not load the tracer and does not pass the version check. The test file record does not show that the process that ran the test was traced: the record can come from another traced process that reads the file. For example, in `prettier --check test/a.test.mjs && NODE_OPTIONS=--no-warnings node --test test/a.test.mjs` the traced first process reads the test file, the test runs untraced, and the audit exits 0 with no warning.

The test file record does not show that every process of the run was traced, see the rows for a worker with its own `env` and for a child that replaces `NODE_OPTIONS`.

Two kinds of release are refused:

- A release with a `module.registerHooks` defect. On 24.11.0, a `module.register` loader, for example `node --import tsx --test`, fails with `ERR_INVALID_RETURN_PROPERTY_VALUE` when an ESM file imports a CommonJS file. The audit then reports a truncated run. On 24.11.0, an earlier tracer that loaded with `--import` also made `delete require.cache[...]` throw a `TypeError` in a CommonJS entry file.
- A release without `module.registerHooks`. On 20.19.5, `typeof require('node:module').registerHooks` is `undefined`. The traced test does not break there, but the tracer cannot record a module load.

Two tests in `crates/cli/tests/tracer_probe_tests.rs` run the first kind of case with the tracer:

- `a_commonjs_file_keeps_require_cache_extensions_and_resolve_paths_under_the_tracer`
- `an_esm_import_of_a_commonjs_file_works_with_a_module_register_loader_under_the_tracer`

Run both tests with a Node release to find out if the gate can accept it.

## Cleanup after an interrupt

`soll audit` removes its temporary trace directory when the session ends. A SIGINT (Ctrl-C) ends `soll` without that cleanup. The directory `soll-trace-<pid>-<nanos>` stays in the temporary directory and holds the tracer file and the trace files. Remove it by hand. A normal exit leaves no directory.
