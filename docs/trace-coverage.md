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
| `globSync`, `glob`, `fs.promises.glob` | yes, as `readdir` of each directory that the glob lists | The glob implementation calls the wrapped `readdir`. The probes ran on node 24.13.0. A glob records no `read` of a match. |
| `opendir`, `opendirSync`, `fs.promises.opendir` | no | The tracer does not wrap them. The probes record no listing, and a `readdirSync` control records one. |
| `readFileSync`, `fs.promises.readFile` and `readFile` on a file that does not exist | yes, as `read`, before the call runs | The tracer records the path at the call and does not see the result. A file that a later change creates at the path changes the run, so the path is a dependency. The report lists it as a miss when the path is outside the static closure. |
| ESM and CommonJS module loads | yes, as `module` | `module.registerHooks` reports each load. `soll audit` accepts node 22.23.0 and later 22, 24.12.0 and later 24, 25.1.0 and later 25, and 26.0.0 and later. It refuses other versions, see [Node versions](#node-versions). |
| Worker thread that runs a file | yes | The worker loads the preload through `NODE_OPTIONS`. |
| Worker thread that runs code with `eval: true` | no | The probe records no read. The cause is not determined. |
| `readSync` or `readFileSync` on a descriptor from a traced `open` | the path is recorded at the `open` | The descriptor call has no path. |
| Read on a descriptor that a parent process opened and passed on | no | No traced `open` gives the path. |
| Non-Node child process | no | Only a Node process loads the preload. |
| Native code, for example `node:sqlite` | no | Native code opens the file without the wrapped calls. |
| `copyFile`, `copyFileSync`, `cp`, `cpSync` and the `fs.promises` forms | no | The probes record no read of the source. |
| `package.json` that module resolution reads | no | Node reads the file inside the resolver. An explicit read of the file is recorded. |
| `existsSync`, `fs.exists` | no | The tracer does not wrap them. The probe records no read, and a `readFileSync` control records one. |
| `statSync`, `lstatSync`, `stat`, `lstat`, `fs.promises.stat`, `fs.promises.lstat` | no | The tracer does not wrap them. The probes record no read, and a `readFileSync` control records one. |
| `accessSync`, `access`, `fs.promises.access` | no | The tracer does not wrap them. The probes record no read, and a `readFileSync` control records one. |

## Node versions

`soll audit` accepts these node versions:

- 22.23.0 and later 22
- 24.12.0 and later 24
- 25.1.0 and later 25
- 26.0.0 and later

On an older release, `module.registerHooks` breaks the traced test in two ways:

- CommonJS code sees `require.cache`, `require.extensions` and `require.resolve.paths` as `undefined`. A test that runs `delete require.cache[...]` throws a `TypeError`.
- A `module.register` loader, for example `node --import tsx --test`, fails with `ERR_INVALID_RETURN_PROPERTY_VALUE` when an ESM file imports a CommonJS file. The audit then reports a truncated run.

The tests `a_commonjs_file_keeps_require_cache_extensions_and_resolve_paths_under_the_tracer` and `an_esm_import_of_a_commonjs_file_works_with_a_module_register_loader_under_the_tracer` in `crates/cli/tests/tracer_probe_tests.rs` run both cases with the tracer. The probes ran on the official Node binaries (linux arm64). Each listed version failed or passed both cases. The versions before 22.15.0 and before 23.5.0 have no `module.registerHooks` and are not listed:

| Result | Versions |
|---|---|
| fail | 22.15.0, 22.15.1, 22.16.0, 22.17.0, 22.17.1, 22.18.0, 22.19.0, 22.20.0, 22.21.0, 22.21.1, 22.22.0, 22.22.1, 22.22.2 |
| fail | 23.5.0, 23.6.0, 23.6.1, 23.7.0, 23.8.0, 23.9.0, 23.10.0, 23.11.0, 23.11.1 |
| fail | 24.0.0, 24.0.1, 24.0.2, 24.1.0, 24.2.0, 24.3.0, 24.4.0, 24.4.1, 24.5.0, 24.6.0, 24.7.0, 24.8.0, 24.9.0, 24.10.0, 24.11.0 |
| fail | 25.0.0 |
| pass | 22.22.3, 22.23.0 to 22.23.5, 22.24.0 |
| pass | 24.11.1, 24.12.0, 24.13.0, 24.13.1, 24.14.0 to 24.24.0 |
| pass | 25.1.0 to 25.9.0 |
| pass | 26.0.0 to 26.15.1 (the binary of 26.8.0 reports `v26.8.0-alpha.0.0.0`) |

The gate refuses 22.22.3 and 24.11.1 although the probes pass there, because the gate checks only the minor version.

## Cleanup after an interrupt

`soll audit` removes its temporary trace directory when the session ends. A SIGINT (Ctrl-C) ends `soll` without that cleanup. The directory `soll-trace-<pid>-<nanos>` stays in the temporary directory and holds the tracer file and the trace files. Remove it by hand. A normal exit leaves no directory.
