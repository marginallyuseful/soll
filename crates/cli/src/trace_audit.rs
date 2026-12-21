//! Trace audit: runs a test command under a file-access tracer and compares the
//! traced reads with the static closure that `soll affected` uses.
//!
//! The tracer is a Node preload that the binary embeds. [`TraceSession`] writes
//! it to a temporary directory, [`run_traced`] starts the command with the
//! preload in `NODE_OPTIONS`, and [`read_trace`] reads the records back.
//! [`audit`] maps the records to repository paths and reports the static misses
//! and the over-selections of one test file.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::output::CliError;
use serde::{Deserialize, Serialize};
use soll_core::{FileId, Interner, RootRelativePath};
use soll_graph::affected::{AffectedSet, SelectionTask};
use soll_graph::types::ImportGraph;
use soll_lockfile::manifest::{classify, ManifestKind};

/// The source of the Node preload that records the trace. The binary embeds it.
pub const TRACER_SOURCE: &str = include_str!("tracer.mjs");

/// The environment variable that names the directory of the trace files.
pub const TRACE_DIR_ENV: &str = "SOLL_TRACE_DIR";

const TRACER_FILE: &str = "tracer.mjs";
const TRACE_EXTENSION: &str = "jsonl";

/// What a traced process did with a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TraceKind {
    /// The module loader loaded the file as a module (ESM or CommonJS).
    Module,
    /// The process read the file contents: `readFile`, `readFileSync`,
    /// `fs.promises.readFile`, `createReadStream`, or `open` for reading.
    Read,
    /// The process listed the directory: `readdir`, `readdirSync` or
    /// `fs.promises.readdir`.
    Readdir,
}

/// One line of a trace file.
///
/// The trace format is JSON Lines. The tracer writes one file for each process
/// to `$SOLL_TRACE_DIR/<pid>.jsonl`, and a worker thread appends to the file of
/// its process. A line is one JSON object with three keys:
///
/// ```text
/// {"pid":4242,"kind":"module","path":"/repo/src/a.mjs"}
/// ```
///
/// - `pid`: the process id that made the access.
/// - `kind`: `module`, `read` or `readdir`, see [`TraceKind`].
/// - `path`: the absolute path. A `file:` URL becomes its file path and a
///   relative path is resolved against the working directory of the process.
///
/// The tracer writes a (`kind`, `path`) pair once for each process. It records
/// paths from every location and does not filter by repository: the reader
/// maps paths to a repository and drops the others. A line that does not parse
/// is skipped. The format has no version field. A change that adds a key or a
/// kind keeps old readers working, because a reader ignores unknown keys.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TraceRecord {
    /// The process id that made the access.
    pub pid: u32,
    /// What the process did with the path.
    pub kind: TraceKind,
    /// The absolute path of the access.
    pub path: String,
}

/// A temporary directory that holds the tracer file and the trace files of one
/// run. The directory is removed when the session is dropped.
#[derive(Debug)]
pub struct TraceSession {
    dir: PathBuf,
}

impl TraceSession {
    /// Creates the temporary directory and writes the embedded tracer into it.
    pub fn create() -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!("soll-trace-{}-{nanos}", std::process::id()));
        std::fs::create_dir(&dir)
            .map_err(|e| format!("cannot create trace directory {}: {e}", dir.display()))?;
        let session = Self { dir };
        std::fs::write(session.tracer_path(), TRACER_SOURCE)
            .map_err(|e| format!("cannot write the tracer: {e}"))?;
        Ok(session)
    }

    /// The directory that [`TRACE_DIR_ENV`] names.
    pub fn trace_dir(&self) -> &Path {
        &self.dir
    }

    /// The path of the tracer file.
    pub fn tracer_path(&self) -> PathBuf {
        self.dir.join(TRACER_FILE)
    }

    /// The value of `NODE_OPTIONS` that loads the tracer in each Node process,
    /// after the options in `existing`.
    pub fn node_options(&self, existing: Option<&str>) -> String {
        let import = format!("--import {}", file_url(&self.tracer_path()));
        match existing {
            Some(options) if !options.trim().is_empty() => format!("{options} {import}"),
            _ => import,
        }
    }

    /// Reads the trace files of the session in a stable order.
    pub fn records(&self) -> Vec<TraceRecord> {
        read_trace(&self.dir)
    }
}

impl Drop for TraceSession {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        match byte {
            b'%' | b' ' | b'#' | b'?' | b'"' | b'\'' => url.push_str(&format!("%{byte:02X}")),
            _ => url.push(char::from(byte)),
        }
    }
    url
}

/// Reads each `*.jsonl` file of `dir` and returns the sorted records without
/// duplicates. A missing directory gives no records.
pub fn read_trace(dir: &Path) -> Vec<TraceRecord> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut records: BTreeSet<TraceRecord> = BTreeSet::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some(TRACE_EXTENSION) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        records.extend(
            text.lines()
                .filter_map(|line| serde_json::from_str::<TraceRecord>(line).ok()),
        );
    }
    records.into_iter().collect()
}

/// The outcome of a command that ran under the tracer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandRun {
    /// The exit code, or `None` when a signal ended the command.
    pub exit_code: Option<i32>,
}

/// Runs `command` in `cwd` with the tracer of `session` loaded in each Node
/// process. The output of the command goes to stderr, so stdout stays free for
/// the report.
///
/// Returns an error when Node or the command cannot start. A command that
/// exits with a non-zero code is not an error.
pub fn run_traced(
    session: &TraceSession,
    command: &[String],
    cwd: &Path,
) -> Result<CommandRun, String> {
    let (program, args) = command
        .split_first()
        .ok_or_else(|| "no command to run".to_string())?;
    let node = Command::new("node")
        .arg("--version")
        .output()
        .map_err(|e| format!("failed to spawn node: {e}"))?;
    if !node.status.success() {
        return Err(format!("node exited with {}", node.status));
    }
    let existing = std::env::var(NODE_OPTIONS_ENV).ok();
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env(TRACE_DIR_ENV, session.trace_dir())
        .env(NODE_OPTIONS_ENV, session.node_options(existing.as_deref()))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to spawn {program}: {e}"))?;
    let mut stderr = std::io::stderr();
    let _ = stderr.write_all(&output.stdout);
    let _ = stderr.write_all(&output.stderr);
    Ok(CommandRun {
        exit_code: output.status.code(),
    })
}

const NODE_OPTIONS_ENV: &str = "NODE_OPTIONS";

/// Returns the static closure of `test`: the files whose change makes
/// `AffectedSet::compute` select the test, and the test itself.
///
/// The closure follows the graph edges that `task` follows. It leaves out the
/// directory dependents, the manifest deopts and the Python taint rule that
/// `soll affected` applies after the graph step. Returns `None` when the test
/// is not a node of the graph.
pub fn static_closure(
    graph: &ImportGraph,
    interner: &Interner,
    test: &str,
    task: SelectionTask,
) -> Option<BTreeSet<String>> {
    let test_id = FileId::new(interner.lookup(test)?);
    graph.node(test_id)?;
    let mut candidates: HashSet<FileId> = HashSet::from([test_id]);
    let mut queue: VecDeque<FileId> = VecDeque::from([test_id]);
    while let Some(current) = queue.pop_front() {
        for edge in graph.imports(current).filter(|e| task.follows(e)) {
            if graph.node(edge.to).is_some() && candidates.insert(edge.to) {
                queue.push_back(edge.to);
            }
        }
    }
    let closure = candidates
        .into_iter()
        .filter(|&candidate| {
            candidate == test_id
                || AffectedSet::compute(&[candidate], graph, task).is_affected(test_id)
        })
        .filter_map(|candidate| graph.node(candidate))
        .map(|node| node.path.as_str().to_owned())
        .collect();
    Some(closure)
}

/// A file that the run read and that the static closure does not contain.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Miss {
    /// The repository path of the file.
    pub path: String,
}

/// The audit result for one test file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditReport {
    /// The repository path of the test file.
    pub test: String,
    /// The command that ran, with its arguments.
    pub command: Vec<String>,
    /// The exit code of the command, `null` when a signal ended it.
    pub exit_code: Option<i32>,
    /// The selection task of the static closure.
    pub task: String,
    /// The number of distinct repository paths that the run accessed.
    pub traced_paths: usize,
    /// Traced reads outside the static closure, sorted by path.
    pub misses: Vec<Miss>,
    /// Closure files that the run did not read, sorted.
    pub over_selections: Vec<String>,
}

/// The JSON envelope of `soll audit --json`: `ok`, `data` and `errors`, with the
/// same shape as the envelope of the other commands, without the timing block.
#[derive(Debug, Serialize)]
pub struct AuditResponse {
    /// Whether the audit ran.
    pub ok: bool,
    /// The report, `null` when the audit did not run.
    pub data: Option<AuditReport>,
    /// The reason that the audit did not run.
    pub errors: Vec<CliError>,
}

impl AuditResponse {
    /// An envelope for an audit that ran.
    pub fn ok(report: AuditReport) -> Self {
        Self {
            ok: true,
            data: Some(report),
            errors: Vec::new(),
        }
    }

    /// An envelope for an audit that did not run.
    pub fn err(error: CliError) -> Self {
        Self {
            ok: false,
            data: None,
            errors: vec![error],
        }
    }

    /// Prints the envelope to stdout with sorted keys.
    pub fn print(&self) {
        let json =
            soll_core::json::to_string(self).expect("audit response serialisation must not fail");
        println!("{json}");
    }
}

/// Maps an absolute traced path to a repository path.
///
/// Returns `None` for a path outside the repository, and for a path in a
/// `node_modules` directory unless it is a `package.json` or a lockfile.
pub fn repository_path(roots: &[PathBuf], absolute: &str) -> Option<String> {
    let path = Path::new(absolute);
    let relative = roots
        .iter()
        .find_map(|root| RootRelativePath::from_absolute(path, root))?;
    let text = relative.as_str();
    if text.is_empty() {
        return Some(".".to_string());
    }
    let in_node_modules = text.split('/').any(|part| part == "node_modules");
    if in_node_modules && !is_manifest(Path::new(text)) {
        return None;
    }
    Some(text.to_owned())
}

fn is_manifest(path: &Path) -> bool {
    classify(path).is_some_and(|kind| kind == ManifestKind::PackageJson || kind.is_lockfile())
}

/// Compares the traced reads with the static closure of `test`.
///
/// `roots` lists the repository root and its canonical form. A traced path
/// that is outside the repository does not count. The test file is neither a
/// miss nor an over-selection.
pub fn audit(
    test: &str,
    roots: &[PathBuf],
    closure: &BTreeSet<String>,
    records: &[TraceRecord],
) -> (Vec<Miss>, Vec<String>, usize) {
    let mut accessed: BTreeSet<String> = BTreeSet::new();
    let mut read: BTreeSet<String> = BTreeSet::new();
    for record in records {
        let Some(path) = repository_path(roots, &record.path) else {
            continue;
        };
        if record.kind != TraceKind::Readdir {
            read.insert(path.clone());
        }
        accessed.insert(path);
    }
    let misses = accessed
        .iter()
        .filter(|path| path.as_str() != test && !closure.contains(*path))
        .map(|path| Miss { path: path.clone() })
        .collect();
    let over_selections = closure
        .iter()
        .filter(|path| path.as_str() != test && !read.contains(*path))
        .cloned()
        .collect();
    (misses, over_selections, accessed.len())
}

/// Renders the report as text: a header, the misses and the over-selections.
pub fn render_text(report: &AuditReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("test: {}\n", report.test));
    out.push_str(&format!("command: {}\n", report.command.join(" ")));
    let code = report
        .exit_code
        .map_or_else(|| "signal".to_string(), |c| c.to_string());
    out.push_str(&format!("exit code: {code}\n"));
    out.push_str(&format!("selection task: {}\n", report.task));
    out.push_str(&format!("traced paths: {}\n", report.traced_paths));
    out.push_str(&format!("static misses: {}\n", report.misses.len()));
    for miss in &report.misses {
        out.push_str(&format!("  {}\n", miss.path));
    }
    out.push_str(&format!(
        "over-selections: {}\n",
        report.over_selections.len()
    ));
    for path in &report.over_selections {
        out.push_str(&format!("  {path}\n"));
    }
    out
}
