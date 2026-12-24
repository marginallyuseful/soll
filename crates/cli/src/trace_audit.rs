//! Trace audit: compares the file reads that a test command traced with the static closure of the test.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use soll_core::{FileId, Interner, RootRelativePath};
use soll_graph::affected::SelectionTask;
use soll_graph::types::ImportGraph;
use soll_lockfile::manifest::{classify, ManifestKind};

/// The source of the Node preload that records the trace. The binary embeds it.
pub const TRACER_SOURCE: &str = include_str!("tracer.cjs");

/// The environment variable that names the directory of the trace files.
pub const TRACE_DIR_ENV: &str = "SOLL_TRACE_DIR";

const TRACER_FILE: &str = "tracer.cjs";
pub(crate) const TRACE_EXTENSION: &str = "jsonl";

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
    /// The process runs a Node release that the tracer refuses, because
    /// `module.registerHooks` breaks the traced test on it. The `path` of the
    /// record is the refusal text, which states the accepted versions. The
    /// tracer installs no hook in that process.
    Unsupported,
    /// The process or worker thread started to run a test file of a batched
    /// run. The records of the same process and thread that follow belong to
    /// that test file.
    Test,
}

/// One line of a trace file.
///
/// The trace format is JSON Lines. The tracer writes one file for each process
/// to `$SOLL_TRACE_DIR/<pid>.jsonl`, and a worker thread appends to the file of
/// its process. A line is one JSON object with four keys:
///
/// ```text
/// {"pid":4242,"tid":0,"kind":"module","path":"/repo/src/a.mjs"}
/// ```
///
/// - `pid`: the process id that made the access.
/// - `tid`: the worker thread id, 0 for the main thread. A line without it
///   reads as 0.
/// - `kind`: `module`, `read`, `readdir`, `unsupported` or `test`, see
///   [`TraceKind`].
/// - `path`: the absolute path. A `file:` URL becomes its file path and a
///   relative path is resolved against the working directory of the process.
///
/// Each Node execution context writes a (`kind`, `path`) pair once. Worker
/// threads append to their process file. The tracer records paths from every
/// location and does not filter by repository: the reader
/// maps paths to a repository and drops the others. A line that does not parse
/// is skipped. The format has no version field. A change that adds a key or a
/// kind keeps old readers working, because a reader ignores unknown keys.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TraceRecord {
    /// The process id that made the access.
    pub pid: u32,
    /// The worker thread id that made the access, 0 for the main thread.
    #[serde(default)]
    pub tid: u32,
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
    /// Creates the temporary directory with mode 0700 on Unix and writes the
    /// embedded tracer into it.
    pub fn create() -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!("soll-trace-{}-{nanos}", std::process::id()));
        create_private_dir(&dir)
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
    /// before the options in `existing`. Node runs each `--require` before any
    /// `--import`, so the tracer loads with `--require` and runs before every
    /// preload of the command.
    pub fn node_options(&self, existing: Option<&str>) -> String {
        let require = format!("--require {}", quote_option(&self.tracer_path()));
        match existing {
            Some(options) if !options.trim().is_empty() => format!("{require} {options}"),
            _ => require,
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

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

fn quote_option(path: &Path) -> String {
    let mut quoted = String::from("\"");
    for character in path.to_string_lossy().chars() {
        if character == '"' || character == '\\' {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('"');
    quoted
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
/// Returns an error when the command cannot start. A command that exits with a
/// non-zero code is not an error.
pub fn run_traced(
    session: &TraceSession,
    command: &[String],
    cwd: &Path,
) -> Result<CommandRun, String> {
    let (program, args) = command
        .split_first()
        .ok_or_else(|| "no command to run".to_string())?;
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

/// Returns an error when the audit cannot rely on the trace: a Node process
/// that the tracer refuses, no module load at all, or no module or read record
/// of the test file.
///
/// The tracer checks the version of each Node process that starts and records
/// a refusal. A run without a module record did not run the tracer in a
/// supported Node. A run with module records but none of the test file traced
/// a parent process only, for example `npm`, while the process that ran the
/// test did not load the tracer. Node records a symlinked test file at its real
/// path, so the check accepts the real path of `test` as well.
pub fn check_trace(test: &str, roots: &[PathBuf], records: &[TraceRecord]) -> Result<(), String> {
    if let Some(refusal) = records
        .iter()
        .find(|record| record.kind == TraceKind::Unsupported)
    {
        return Err(refusal.path.clone());
    }
    if !records
        .iter()
        .any(|record| record.kind == TraceKind::Module)
    {
        return Err("no module loads were traced".to_string());
    }
    let test_paths = roots
        .first()
        .map(|root| repository_paths(roots, &root.join(test).to_string_lossy()))
        .unwrap_or_default();
    let traced_test = records.iter().any(|record| {
        matches!(record.kind, TraceKind::Module | TraceKind::Read)
            && repository_paths(roots, &record.path)
                .iter()
                .any(|path| path == test || test_paths.contains(path))
    });
    if !traced_test {
        return Err(format!(
            "no module or read record of the test file {test}: the process that runs the test was not traced"
        ));
    }
    Ok(())
}

/// Returns the static closure of `test`: the files whose change makes
/// `AffectedSet::compute_for_tests` select the test, and the test itself.
///
/// The closure follows the graph edges that test selection follows. It leaves out the
/// directory dependents, the manifest deopts and the Python taint rule that
/// `soll affected` applies after the graph step. Returns `None` when the test
/// is not a node of the graph.
pub fn static_closure(
    graph: &ImportGraph,
    interner: &Interner,
    test: &str,
) -> Option<BTreeSet<String>> {
    let test_id = FileId::new(interner.lookup(test)?);
    graph.node(test_id)?;
    let mut reached: HashSet<FileId> = HashSet::from([test_id]);
    let mut queue: VecDeque<FileId> = VecDeque::from([test_id]);
    while let Some(current) = queue.pop_front() {
        for edge in graph
            .imports(current)
            .filter(|e| SelectionTask::Test.follows(e))
        {
            if graph.node(edge.to).is_some() && reached.insert(edge.to) {
                queue.push_back(edge.to);
            }
        }
    }
    let closure = reached
        .into_iter()
        .filter_map(|candidate| graph.node(candidate))
        .map(|node| node.path.as_str().to_owned())
        .collect();
    Some(closure)
}

/// The class of a static miss. It tells what kind of selection rule the miss
/// calls for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MissClass {
    /// A source module outside the closure. The static graph misses it, so a
    /// change of the file can break the test without selecting it.
    Module,
    /// A test-runner config, a `package.json` or a lockfile. A change of the
    /// file counts for all tests that use that config.
    Config,
    /// A directory listing. It counts only for test discovery.
    Discovery,
    /// Any other file, for example a fixture.
    Data,
}

impl MissClass {
    /// The class name as the reports print it.
    pub fn as_str(self) -> &'static str {
        match self {
            MissClass::Module => "module",
            MissClass::Config => "config",
            MissClass::Discovery => "discovery",
            MissClass::Data => "data",
        }
    }
}

const SOURCE_EXTENSIONS: &[&str] = &["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts"];

fn is_runner_config(name: &str) -> bool {
    name.contains(".config.")
        || (name.starts_with("tsconfig") && name.ends_with(".json"))
        || (name.starts_with("jsconfig") && name.ends_with(".json"))
        || name.starts_with("vitest.workspace.")
        || name.starts_with(".mocharc")
        || name.starts_with(".babelrc")
        || name == "bunfig.toml"
        || name == "deno.json"
        || name == "deno.jsonc"
}

/// Classifies a traced path that the static closure does not contain.
///
/// The rules apply in this order:
///
/// - `discovery`: the process only listed the path, so it is a directory.
/// - `config`: the file is a `package.json`, a lockfile or a test-runner config.
///   A runner config counts although the module loader loaded it.
/// - `module`: the module loader loaded the file, or it has a source extension
///   (`ts`, `tsx`, `js`, `jsx`, `mjs`, `cjs`, `mts`, `cts`). A runner that
///   transforms sources reads them with `readFile` and not through the loader.
/// - `data`: any other file.
pub fn miss_class(path: &str, kinds: &[TraceKind]) -> MissClass {
    if kinds.iter().all(|kind| *kind == TraceKind::Readdir) {
        return MissClass::Discovery;
    }
    let file = Path::new(path);
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or(path);
    if is_manifest(file) || is_runner_config(name) {
        return MissClass::Config;
    }
    let has_source_extension = file
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SOURCE_EXTENSIONS.contains(&e));
    if kinds.contains(&TraceKind::Module) || has_source_extension {
        return MissClass::Module;
    }
    MissClass::Data
}

/// A file that the run read and that the static closure does not contain.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Miss {
    /// The repository path of the file.
    pub path: String,
    /// The class of the miss, see [`MissClass`].
    pub class: MissClass,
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
    /// `true` when the command did not exit with code 0. The run can stop
    /// before it reads all files, so the lists of misses and over-selections
    /// can be incomplete.
    pub incomplete: bool,
    /// The number of distinct repository paths that the run accessed.
    pub traced_paths: usize,
    /// Traced reads outside the static closure, sorted by path.
    pub misses: Vec<Miss>,
    /// Closure files that the run did not read, sorted.
    pub over_selections: Vec<String>,
    /// The number of inputs that `--record` stored. It is 0 when the run
    /// failed and the stored trace was removed. Absent without `--record`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded_inputs: Option<usize>,
}

/// Maps an absolute traced path to its repository paths.
///
/// The result holds the real path of the file and the traced path, in that
/// order, without duplicates. A read through a workspace symlink such as
/// `node_modules/lib` gives the file in the package, because the
/// `node_modules` rule drops the traced path. A read of a symlink inside the
/// repository gives both the link and its target. A path whose real path maps
/// to no repository path keeps its traced form.
///
/// The result is empty for a path outside the repository, and for a path in a
/// `node_modules` directory unless it is a `package.json` or a lockfile.
pub fn repository_paths(roots: &[PathBuf], absolute: &str) -> Vec<String> {
    let path = Path::new(absolute);
    let mut paths: Vec<String> = Vec::new();
    let real = real_path(path).and_then(|real| lexical_repository_path(roots, &real));
    for candidate in real.into_iter().chain(lexical_repository_path(roots, path)) {
        if !paths.contains(&candidate) {
            paths.push(candidate);
        }
    }
    paths
}

fn real_path(path: &Path) -> Option<PathBuf> {
    if let Ok(real) = path.canonicalize() {
        return Some(real);
    }
    let parent = path.parent()?.canonicalize().ok()?;
    Some(parent.join(path.file_name()?))
}

fn lexical_repository_path(roots: &[PathBuf], path: &Path) -> Option<String> {
    let text = root_relative_text(roots, path)?;
    let in_node_modules = text.split('/').any(|part| part == "node_modules");
    if in_node_modules && !is_manifest(Path::new(&text)) {
        return None;
    }
    Some(text)
}

fn root_relative_text(roots: &[PathBuf], path: &Path) -> Option<String> {
    let relative = roots
        .iter()
        .find_map(|root| RootRelativePath::from_absolute(path, root))?;
    let text = relative.as_str();
    if text.is_empty() {
        return Some(".".to_string());
    }
    Some(text.to_owned())
}

/// Maps an absolute traced path to its paths below the repository root, the
/// real path first and the traced path second, without duplicates. Unlike
/// [`repository_paths`], the result keeps the files in `node_modules`.
pub(crate) fn root_relative_paths(roots: &[PathBuf], absolute: &str) -> Vec<String> {
    let path = Path::new(absolute);
    let real = real_path(path).and_then(|real| root_relative_text(roots, &real));
    let mut paths: Vec<String> = Vec::new();
    for candidate in real.into_iter().chain(root_relative_text(roots, path)) {
        if !paths.contains(&candidate) {
            paths.push(candidate);
        }
    }
    paths
}

pub(crate) fn is_manifest(path: &Path) -> bool {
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
    let mut accessed: BTreeMap<String, Vec<TraceKind>> = BTreeMap::new();
    for record in records {
        for path in repository_paths(roots, &record.path) {
            let kinds = accessed.entry(path).or_default();
            if !kinds.contains(&record.kind) {
                kinds.push(record.kind);
            }
        }
    }
    let misses = accessed
        .iter()
        .filter(|(path, _)| path.as_str() != test && !closure.contains(*path))
        .map(|(path, kinds)| Miss {
            path: path.clone(),
            class: miss_class(path, kinds),
        })
        .collect();
    let over_selections = closure
        .iter()
        .filter(|path| {
            path.as_str() != test
                && !accessed
                    .get(*path)
                    .is_some_and(|kinds| kinds.iter().any(|k| *k != TraceKind::Readdir))
        })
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
    if report.incomplete {
        let cause = report.exit_code.map_or_else(
            || "a signal ended the command".to_string(),
            |c| format!("the command exited with {c}"),
        );
        out.push_str(&format!(
            "incomplete: {cause}, so the lists can miss files\n"
        ));
    }
    out.push_str(&format!("traced paths: {}\n", report.traced_paths));
    out.push_str(&format!("static misses: {}\n", report.misses.len()));
    for miss in &report.misses {
        out.push_str(&format!("  {} {}\n", miss.class.as_str(), miss.path));
    }
    out.push_str(&format!(
        "over-selections: {}\n",
        report.over_selections.len()
    ));
    for path in &report.over_selections {
        out.push_str(&format!("  {path}\n"));
    }
    if let Some(recorded) = report.recorded_inputs {
        out.push_str(&format!("recorded inputs: {recorded}\n"));
    }
    out
}
