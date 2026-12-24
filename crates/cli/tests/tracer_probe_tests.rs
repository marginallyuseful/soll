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
