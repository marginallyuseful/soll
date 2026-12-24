use std::process::Command;

use soll_cli::trace_audit::{TraceKind, TraceRecord, TraceSession};
use tempfile::TempDir;

const FIXTURE_TEXT: &str = "fixture contents\n";

struct ProbeRun {
    file: String,
    records: Vec<TraceRecord>,
}

impl ProbeRun {
    fn kinds_of(&self, path: &str) -> Vec<TraceKind> {
        self.records
            .iter()
            .filter(|record| record.path == path)
            .map(|record| record.kind)
            .collect()
    }

    fn reads(&self, path: &str) -> bool {
        self.kinds_of(path).contains(&TraceKind::Read)
    }
}

fn probe(body: &str, control: bool) -> ProbeRun {
    let dir = TempDir::new().expect("create temp dir");
    let file = dir.path().join("fixture.txt");
    std::fs::write(&file, FIXTURE_TEXT).unwrap();
    let script = format!(
        "import fs from 'node:fs';\nimport fsp from 'node:fs/promises';\nconst file = process.argv[2];\n{body}\nif (process.env.SOLL_PROBE_CONTROL === '1') fs.readFileSync(file);\n"
    );
    let script_path = dir.path().join("probe.mjs");
    std::fs::write(&script_path, script).unwrap();
    let session = TraceSession::create().expect("create trace session");
    let output = Command::new("node")
        .arg("--no-warnings")
        .arg(&script_path)
        .arg(&file)
        .env("SOLL_TRACE_DIR", session.trace_dir())
        .env("NODE_OPTIONS", session.node_options(None))
        .env("SOLL_PROBE_CONTROL", if control { "1" } else { "0" })
        .output()
        .expect("spawn node");
    assert!(
        output.status.success(),
        "probe failed\nbody: {body}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    ProbeRun {
        file: file.to_string_lossy().into_owned(),
        records: session.records(),
    }
}

fn open_sync_body(flags: &str) -> String {
    format!("fs.closeSync(fs.openSync(file, {flags}));")
}

#[test]
fn the_tracer_records_an_open_that_can_read_the_file() {
    let bodies = [
        open_sync_body("'r'"),
        open_sync_body("'rs'"),
        open_sync_body("'r+'"),
        open_sync_body("'rs+'"),
        open_sync_body("'w+'"),
        open_sync_body("'a+'"),
        open_sync_body("fs.constants.O_RDWR"),
        open_sync_body("fs.constants.O_RDONLY"),
        open_sync_body("undefined"),
        "const handle = await fsp.open(file, 'r+'); await handle.close();".to_string(),
        "const handle = await fsp.open(file, 'a+'); await handle.close();".to_string(),
        "await new Promise((resolve, reject) => fs.open(file, 'r+', (error, fd) => error ? reject(error) : fs.close(fd, resolve)));".to_string(),
        "await new Promise((resolve, reject) => fs.open(file, (error, fd) => error ? reject(error) : fs.close(fd, resolve)));".to_string(),
        "await new Promise((resolve, reject) => fs.open(file, 'r+', 0o644, (error, fd) => error ? reject(error) : fs.close(fd, resolve)));".to_string(),
    ];
    let unrecorded: Vec<&String> = bodies
        .iter()
        .filter(|body| {
            let run = probe(body, false);
            !run.reads(&run.file)
        })
        .collect();
    assert!(unrecorded.is_empty(), "no read record for: {unrecorded:#?}");
}

#[test]
fn the_tracer_drops_an_open_that_can_only_write() {
    let flags = [
        "'w'",
        "'wx'",
        "'xw'",
        "'a'",
        "'ax'",
        "'xa'",
        "'as'",
        "'sa'",
        "fs.constants.O_WRONLY | fs.constants.O_CREAT",
    ];
    for flag in flags {
        let body = format!(
            "const out = file + '.out'; fs.rmSync(out, {{ force: true }}); fs.closeSync(fs.openSync(out, {flag}));"
        );
        let run = probe(&body, true);
        let out = format!("{}.out", run.file);
        assert!(!run.reads(&out), "a write-only open was recorded: {flag}");
        assert!(run.reads(&run.file), "positive control missing: {flag}");
    }
}

#[test]
fn the_tracer_records_a_read_stream_and_a_read_file() {
    let bodies = [
        "await new Promise((resolve, reject) => fs.createReadStream(file).on('error', reject).on('close', resolve).resume());",
        "fs.readFileSync(file);",
        "await fsp.readFile(file);",
    ];
    for body in bodies {
        let run = probe(body, false);
        assert!(run.reads(&run.file), "no read record for: {body}");
    }
}

#[test]
fn the_tracer_keeps_its_records_when_a_test_stubs_the_file_writer() {
    let body = "fs.writeFileSync = () => {};\nfs.readFileSync(file);";
    let run = probe(body, false);
    assert!(
        run.reads(&run.file),
        "the stub of writeFileSync dropped the record: {:?}",
        run.records
    );
}

#[test]
fn the_tracer_does_not_call_a_function_that_a_test_counts() {
    let body = r#"const counts = {};
for (const name of ['writeFileSync', 'appendFileSync', 'writeSync', 'openSync']) {
  const original = fs[name];
  fs[name] = (...args) => {
    if (args[0] !== file) counts[name] = (counts[name] ?? 0) + 1;
    return original(...args);
  };
}
fs.readFileSync(file);
if (Object.keys(counts).length > 0) throw new Error('the tracer called a patched function: ' + JSON.stringify(counts));"#;
    let run = probe(body, false);
    assert!(
        run.reads(&run.file),
        "no read record with the counting stubs: {:?}",
        run.records
    );
}

fn assert_untraced(name: &str, body: &str) {
    let without_control = probe(body, false);
    assert!(
        without_control.kinds_of(&without_control.file).is_empty(),
        "{name} is traced now: move its row in docs/trace-coverage.md to traced"
    );
    let with_control = probe(body, true);
    assert!(
        with_control.reads(&with_control.file),
        "{name}: the positive control did not record the read"
    );
}

fn assert_traced(name: &str, body: &str) {
    let run = probe(body, false);
    assert!(
        run.reads(&run.file),
        "{name} is not traced: move its row in docs/trace-coverage.md to not traced"
    );
}

const FIXTURE_CHECK: &str =
    "if (text !== 'fixture contents\\n') throw new Error('operation did not read the fixture');";

#[test]
fn the_tracer_does_not_see_a_non_node_child_process() {
    let body = format!(
        r#"const {{ spawnSync }} = await import('node:child_process');
const child = spawnSync('/bin/cat', [file], {{ encoding: 'utf8' }});
const text = child.stdout;
{FIXTURE_CHECK}"#
    );
    assert_untraced("a non-Node child process", &body);
}

#[test]
fn the_tracer_does_not_see_native_code() {
    let body = r#"fs.rmSync(file);
const { DatabaseSync } = await import('node:sqlite');
const writer = new DatabaseSync(file);
writer.exec("CREATE TABLE items (value TEXT); INSERT INTO items VALUES ('fixture contents');");
writer.close();
const reader = new DatabaseSync(file, { readOnly: true });
const value = reader.prepare('SELECT value FROM items').get().value;
reader.close();
if (value !== 'fixture contents') throw new Error('sqlite did not read the fixture');"#;
    assert_untraced("native code", body);
}

#[test]
fn the_tracer_does_not_see_a_file_copy() {
    let copies = [
        ("copyFileSync", "fs.copyFileSync(file, copy);"),
        ("cpSync", "fs.cpSync(file, copy);"),
        ("fs.copyFile", "await new Promise((resolve, reject) => fs.copyFile(file, copy, (error) => error ? reject(error) : resolve()));"),
        ("fs.cp", "await new Promise((resolve, reject) => fs.cp(file, copy, (error) => error ? reject(error) : resolve()));"),
        ("fs.promises.copyFile", "await fsp.copyFile(file, copy);"),
        ("fs.promises.cp", "await fsp.cp(file, copy);"),
    ];
    for (name, copy) in copies {
        let body = format!(
            "const copy = file + '.copy';\n{copy}\nconst text = fs.readFileSync(copy, 'utf8');\n{FIXTURE_CHECK}"
        );
        assert_untraced(name, &body);
    }
}

#[test]
fn the_tracer_does_not_see_a_read_through_an_inherited_descriptor() {
    let body = r#"const { spawnSync } = await import('node:child_process');
const script = "process.stdout.write(require('node:fs').readFileSync(3, 'utf8'))";
const child = spawnSync('/bin/sh', ['-c', 'exec "$0" -e "$1" 3< "$2"', process.execPath, script, file], { encoding: 'utf8' });
const text = child.stdout;
if (text !== 'fixture contents\n') throw new Error('descriptor read failed');"#;
    assert_untraced("a read through an inherited descriptor", body);
}

#[test]
fn the_tracer_records_the_path_when_a_traced_open_gives_the_descriptor() {
    let body = format!(
        "const fd = fs.openSync(file, 'r');\nconst buffer = Buffer.alloc(64);\nconst size = fs.readSync(fd, buffer, 0, buffer.length, 0);\nfs.closeSync(fd);\nconst text = buffer.subarray(0, size).toString();\n{FIXTURE_CHECK}"
    );
    assert_traced("a read through a descriptor of a traced open", &body);
}

fn worker_body(source: &str, options: &str) -> String {
    format!(
        r#"const {{ Worker }} = await import('node:worker_threads');
const dir = file.slice(0, file.lastIndexOf('/'));
const source = {source};
const target = {options};
const text = await new Promise((resolve, reject) => {{
  const worker = target.eval ? new Worker(source, target) : new Worker((fs.writeFileSync(dir + '/worker.cjs', source), dir + '/worker.cjs'), target);
  worker.on('message', resolve);
  worker.on('error', reject);
}});
{FIXTURE_CHECK}"#
    )
}

const WORKER_SOURCE: &str = r#""const { workerData, parentPort } = require('node:worker_threads'); parentPort.postMessage(require('node:fs').readFileSync(workerData, 'utf8'));""#;

#[test]
fn the_tracer_sees_a_read_in_a_worker_thread_that_runs_a_file() {
    let body = worker_body(WORKER_SOURCE, "{ eval: false, workerData: file }");
    assert_traced("a read in a worker that runs a file", &body);
}

#[test]
fn the_tracer_sees_a_read_in_a_worker_thread_that_runs_eval_code() {
    let body = worker_body(WORKER_SOURCE, "{ eval: true, workerData: file }");
    assert_traced("a read in a worker that runs eval code", &body);
}

#[test]
fn the_tracer_does_not_see_a_read_in_a_worker_thread_with_an_empty_env() {
    let body = worker_body(WORKER_SOURCE, "{ eval: false, workerData: file, env: {} }");
    assert_untraced(
        "a read in a worker that runs a file with an empty env",
        &body,
    );
}

#[test]
fn the_tracer_does_not_see_a_child_process_that_sets_its_own_node_options() {
    let body = format!(
        r#"const {{ spawnSync }} = await import('node:child_process');
const script = "process.stdout.write(require('node:fs').readFileSync(process.argv[1], 'utf8'))";
const child = spawnSync(process.execPath, ['-e', script, file], {{ encoding: 'utf8', env: {{ ...process.env, NODE_OPTIONS: '--no-warnings' }} }});
const text = child.stdout;
{FIXTURE_CHECK}"#
    );
    assert_untraced("a Node child with its own NODE_OPTIONS", &body);
}

const LOADER_SOURCE: &str = "import fs from 'node:fs'; export async function load(url, context, next) { if (url.endsWith('/loaded.mjs')) { const text = fs.readFileSync(process.env.SOLL_PROBE_FILE, 'utf8'); return { format: 'module', source: 'export default ' + JSON.stringify(text), shortCircuit: true }; } return next(url, context); }";

#[test]
fn the_tracer_does_not_see_a_read_in_the_thread_of_a_module_register_loader() {
    let body = format!(
        r#"const {{ register }} = await import('node:module');
const {{ pathToFileURL }} = await import('node:url');
const dir = file.slice(0, file.lastIndexOf('/'));
fs.writeFileSync(dir + '/loader.mjs', {LOADER_SOURCE:?});
fs.writeFileSync(dir + '/loaded.mjs', 'export default null;');
process.env.SOLL_PROBE_FILE = file;
register(pathToFileURL(dir + '/loader.mjs'));
const text = (await import(pathToFileURL(dir + '/loaded.mjs').href)).default;
{FIXTURE_CHECK}"#
    );
    assert_untraced("a read in a module.register loader thread", &body);
}

#[test]
fn the_tracer_sees_a_directory_listing() {
    let bodies = [
        "fs.readdirSync(require_dir);",
        "await fsp.readdir(require_dir);",
        "await new Promise((resolve, reject) => fs.readdir(require_dir, (error) => error ? reject(error) : resolve()));",
    ];
    for body in bodies {
        let body = format!("const require_dir = file.slice(0, file.lastIndexOf('/'));\n{body}");
        let run = probe(&body, false);
        let dir = run.file[..run.file.rfind('/').unwrap()].to_string();
        assert!(
            run.kinds_of(&dir).contains(&TraceKind::Readdir),
            "no readdir record for: {body}"
        );
    }
}

fn probe_directory(body: &str, control: bool) -> (ProbeRun, String) {
    let body = format!("const dir = file.slice(0, file.lastIndexOf('/'));\n{body}");
    let run = probe(&body, control);
    let dir = run.file[..run.file.rfind('/').unwrap()].to_string();
    (run, dir)
}

#[test]
fn the_tracer_sees_a_glob_as_a_directory_listing() {
    let bodies = [
        "fs.globSync('*.txt', { cwd: dir });",
        "await new Promise((resolve, reject) => fs.glob('*.txt', { cwd: dir }, (error) => error ? reject(error) : resolve()));",
        "for await (const entry of fsp.glob('*.txt', { cwd: dir })) { void entry; }",
    ];
    for body in bodies {
        let (run, dir) = probe_directory(body, false);
        assert!(
            run.kinds_of(&dir).contains(&TraceKind::Readdir),
            "a glob is not traced now: {body}"
        );
        assert!(
            !run.reads(&run.file),
            "a glob records a read of a match: {body}"
        );
    }
}

#[test]
fn the_tracer_does_not_see_opendir() {
    let bodies = [
        "const handle = fs.opendirSync(dir); handle.readSync(); handle.closeSync();",
        "await new Promise((resolve, reject) => fs.opendir(dir, (error, handle) => error ? reject(error) : handle.close(resolve)));",
        "const handle = await fsp.opendir(dir); for await (const entry of handle) { void entry; }",
    ];
    for body in bodies {
        let (without_control, dir) = probe_directory(body, false);
        assert!(
            without_control.kinds_of(&dir).is_empty(),
            "opendir is traced now: move its row in docs/trace-coverage.md to traced: {body}"
        );
        let (with_control, dir) = probe_directory(&format!("{body}\nfs.readdirSync(dir);"), false);
        assert!(
            with_control.kinds_of(&dir).contains(&TraceKind::Readdir),
            "positive control: readdirSync is not traced: {body}"
        );
    }
}

#[test]
fn the_tracer_records_a_read_of_a_file_that_does_not_exist() {
    let bodies = [
        "try { fs.readFileSync(missing); } catch {}",
        "await fsp.readFile(missing).catch(() => {});",
        "await new Promise((resolve) => fs.readFile(missing, () => resolve()));",
    ];
    for body in bodies {
        let body = format!("const missing = file + '.missing';\n{body}");
        let run = probe(&body, false);
        let missing = format!("{}.missing", run.file);
        assert!(
            run.reads(&missing),
            "a failed read is not recorded now: move its row in docs/trace-coverage.md: {body}"
        );
    }
}

#[test]
fn the_tracer_records_the_module_loads_of_esm_and_commonjs_files() {
    let body = r#"const dir = file.slice(0, file.lastIndexOf('/'));
fs.writeFileSync(dir + '/dep.mjs', 'export const value = 1;\n');
fs.writeFileSync(dir + '/dep.cjs', 'module.exports = { value: 2 };\n');
await import(dir + '/dep.mjs');
const { createRequire } = await import('node:module');
createRequire(import.meta.url)(dir + '/dep.cjs');"#;
    let run = probe(body, false);
    let dir = run.file[..run.file.rfind('/').unwrap()].to_string();
    for name in ["dep.mjs", "dep.cjs"] {
        let path = format!("{dir}/{name}");
        assert!(
            run.kinds_of(&path).contains(&TraceKind::Module),
            "no module record for {name}: {:?}",
            run.records
        );
    }
}

#[test]
fn the_tracer_does_not_record_the_package_json_that_module_resolution_reads() {
    let body = r#"const dir = file.slice(0, file.lastIndexOf('/'));
fs.mkdirSync(dir + '/node_modules/dep', { recursive: true });
fs.writeFileSync(dir + '/node_modules/dep/package.json', '{"name":"dep","main":"index.js"}\n');
fs.writeFileSync(dir + '/node_modules/dep/index.js', 'module.exports = 1;\n');
await import('dep');"#;
    let run = probe(body, false);
    let dir = run.file[..run.file.rfind('/').unwrap()].to_string();
    assert!(
        run.kinds_of(&format!("{dir}/node_modules/dep/index.js"))
            .contains(&TraceKind::Module),
        "positive control: the loaded module has no record: {:?}",
        run.records
    );
    assert!(
        run.kinds_of(&format!("{dir}/node_modules/dep/package.json"))
            .is_empty(),
        "package.json is traced now: move its row in docs/trace-coverage.md to traced"
    );
}

struct ScriptRun {
    success: bool,
    output: String,
    records: Vec<TraceRecord>,
    dir: String,
}

fn run_script(files: &[(&str, &str)], entry: &str, traced: bool) -> ScriptRun {
    run_script_with_args(files, &[], entry, traced)
}

fn run_script_with_args(
    files: &[(&str, &str)],
    node_args: &[&str],
    entry: &str,
    traced: bool,
) -> ScriptRun {
    let dir = TempDir::new().expect("create temp dir");
    for (name, content) in files {
        std::fs::write(dir.path().join(name), content).unwrap();
    }
    let session = TraceSession::create().expect("create trace session");
    let mut command = Command::new("node");
    command
        .arg("--no-warnings")
        .args(node_args)
        .arg(dir.path().join(entry))
        .current_dir(dir.path());
    if traced {
        command
            .env("SOLL_TRACE_DIR", session.trace_dir())
            .env("NODE_OPTIONS", session.node_options(None));
    }
    let output = command.output().expect("spawn node");
    ScriptRun {
        success: output.status.success(),
        output: format!(
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        records: session.records(),
        dir: dir.path().to_string_lossy().into_owned(),
    }
}

fn assert_module_record(run: &ScriptRun, name: &str) {
    let path = format!("{}/{name}", run.dir);
    assert!(
        run.records
            .iter()
            .any(|record| record.path.ends_with(&format!("/{name}"))
                && record.kind == TraceKind::Module),
        "no module record for {path}: {:?}",
        run.records
    );
}

const COMMONJS_CACHE_FILES: [(&str, &str); 2] = [
    ("dep.cjs", "module.exports = { value: 1 };\n"),
    (
        "entry.cjs",
        r#"const dep = require.resolve('./dep.cjs');
require('./dep.cjs');
for (const name of ['cache', 'extensions']) {
  if (typeof require[name] !== 'object') throw new Error('require.' + name + ' is ' + typeof require[name]);
}
if (typeof require.resolve.paths !== 'function') throw new Error('require.resolve.paths is ' + typeof require.resolve.paths);
delete require.cache[dep];
require('./dep.cjs');
"#,
    ),
];

#[test]
fn a_commonjs_file_keeps_require_cache_extensions_and_resolve_paths_under_the_tracer() {
    let control = run_script(&COMMONJS_CACHE_FILES, "entry.cjs", false);
    assert!(
        control.success,
        "the probe fails without the tracer: {}",
        control.output
    );
    let run = run_script(&COMMONJS_CACHE_FILES, "entry.cjs", true);
    assert!(run.success, "the traced probe fails: {}", run.output);
    assert_module_record(&run, "dep.cjs");
}

const REGISTER_LOADER_FILES: [(&str, &str); 3] = [
    ("dep.cjs", "module.exports = { value: 1 };\n"),
    (
        "loader.mjs",
        "export async function load(url, context, nextLoad) {\n  return nextLoad(url, context);\n}\n",
    ),
    (
        "entry.mjs",
        "import { register } from 'node:module';\nregister('./loader.mjs', import.meta.url);\nconst dep = await import('./dep.cjs');\nif (dep.default.value !== 1) throw new Error('wrong export');\n",
    ),
];

#[test]
fn an_esm_import_of_a_commonjs_file_works_with_a_module_register_loader_under_the_tracer() {
    let control = run_script(&REGISTER_LOADER_FILES, "entry.mjs", false);
    assert!(
        control.success,
        "the probe fails without the tracer: {}",
        control.output
    );
    let run = run_script(&REGISTER_LOADER_FILES, "entry.mjs", true);
    assert!(run.success, "the traced probe fails: {}", run.output);
    assert_module_record(&run, "dep.cjs");
}

fn assert_all_untraced(name: &str, bodies: &[&str]) {
    for body in bodies {
        assert_untraced(&format!("{name}: {body}"), body);
    }
}

#[test]
fn the_tracer_does_not_see_exists_sync() {
    assert_all_untraced(
        "existsSync",
        &[
            "fs.existsSync(file);",
            "await new Promise((resolve) => fs.exists(file, () => resolve()));",
        ],
    );
}

#[test]
fn the_tracer_does_not_see_stat() {
    assert_all_untraced(
        "stat",
        &[
            "fs.statSync(file);",
            "fs.lstatSync(file);",
            "await fsp.stat(file);",
            "await fsp.lstat(file);",
            "await new Promise((resolve, reject) => fs.stat(file, (error) => error ? reject(error) : resolve()));",
            "await new Promise((resolve, reject) => fs.lstat(file, (error) => error ? reject(error) : resolve()));",
        ],
    );
}

#[test]
fn the_tracer_does_not_see_access() {
    assert_all_untraced(
        "access",
        &[
            "fs.accessSync(file);",
            "await fsp.access(file);",
            "await new Promise((resolve, reject) => fs.access(file, (error) => error ? reject(error) : resolve()));",
        ],
    );
}

fn assert_read_record(run: &ScriptRun, name: &str) {
    assert!(
        run.records
            .iter()
            .any(|record| record.path == format!("{}/{name}", run.dir)
                && record.kind == TraceKind::Read),
        "no read record for {name}: {:?}\n{}",
        run.records,
        run.output
    );
}

#[test]
fn the_tracer_sees_open_as_blob() {
    let body = format!(
        "const blob = await fs.openAsBlob(file);\nconst text = await blob.text();\n{FIXTURE_CHECK}"
    );
    assert_traced("openAsBlob", &body);
}

#[test]
fn the_tracer_sees_load_env_file_with_a_path() {
    assert_traced(
        "process.loadEnvFile with a path",
        "process.loadEnvFile(file);",
    );
}

const ENV_FILES: [(&str, &str); 2] = [
    (".env", "SOLL_ENV_VALUE=1\n"),
    ("entry.mjs", "process.loadEnvFile();\n"),
];

#[test]
fn the_tracer_sees_load_env_file_without_a_path_as_the_env_file_of_the_working_directory() {
    let run = run_script(&ENV_FILES, "entry.mjs", true);
    assert!(run.success, "{}", run.output);
    assert_read_record(&run, ".env");
}

const ENV_ENTRY: [(&str, &str); 2] = [
    (".env", "SOLL_ENV_VALUE=1\n"),
    (
        "entry.mjs",
        "if (process.env.SOLL_ENV_VALUE !== '1') throw new Error('env file not loaded');\n",
    ),
];

#[test]
fn the_tracer_sees_the_env_file_of_the_env_file_option() {
    for args in [
        vec!["--env-file=.env"],
        vec!["--env-file", ".env"],
        vec!["--env-file-if-exists=.env"],
        vec!["--env-file-if-exists", ".env"],
    ] {
        let run = run_script_with_args(&ENV_ENTRY, &args, "entry.mjs", true);
        assert!(run.success, "{args:?}: {}", run.output);
        assert_read_record(&run, ".env");
    }
}
