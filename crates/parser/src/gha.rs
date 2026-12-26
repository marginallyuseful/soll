//! GitHub Actions file parser for the soll import-graph pipeline.
//!
//! `GitHubActionsParser` handles two distinct file types under `.github/`:
//!
//! - **Composite action files** (`.github/actions/<name>/action.yml`): Parsed
//!   for `runs.steps[].uses` entries that reference local actions (`./…`). Each
//!   local reference becomes an [`ImportRecord`] pointing to the action's
//!   `action.yml` file. File-level exports are not produced.
//!
//! - **Workflow files** (`.github/workflows/<name>.yml`): Parsed into a single
//!   [`ParsedFile`] with four annotations that capture per-job metadata:
//!   - `gha.all_jobs` — full metadata per job (`Vec<GhaJobInfo>`)
//!   - `gha.job_hashes` — BLAKE3 content hash per job (`HashMap<String, Vec<u8>>`)
//!   - `gha.needs_graph` — needs dependencies per job (`HashMap<String, Vec<String>>`)
//!   - `gha.job_uses` — local action/workflow paths per job (`HashMap<String, Vec<String>>`)
//!     All local `uses:` references across all jobs are collected as deduplicated
//!     file-level imports on the `ParsedFile`.
//!
//! Per-job content hashes are BLAKE3 digests computed from workflow-level shared
//! keys (`on`, `env`, `permissions`, `concurrency`, `defaults`) plus the job's
//! own YAML subtree. This enables structural diffing: if only an unrelated job
//! changes, the hash for the unchanged job is stable.

use std::collections::{BTreeSet, HashMap};

use serde_yaml::Value;
use soll_core::category::Language;
use soll_core::gha::{
    node_script_candidates, GhaJobInfo, GHA_ALL_JOBS, GHA_JOB_HASHES, GHA_JOB_USES,
    GHA_NEEDS_GRAPH, GHA_RUN_NAMED, GHA_RUN_NODE, GHA_RUN_TOKENS, GHA_RUN_UNKNOWN_DIRECTORY,
};
use soll_core::path::RootRelativePath;
use soll_core::{Annotations, DiagnosticBag, FileId, Interner, ModuleSpecifier, Span};

use crate::traits::LanguageParser;
use crate::types::{ImportRecord, ParsedFile};

/// Shared workflow-level keys that affect every job's hash.
///
/// When any of these keys change in a workflow file, all job hashes are
/// invalidated. This is intentional: changes to `env`, `permissions`, or
/// `concurrency` at the workflow level may affect every job's behaviour.
const SHARED_KEYS: &[&str] = &["on", "env", "permissions", "concurrency", "defaults"];

/// The languages handled by `GitHubActionsParser`.
///
/// Stored as a static slice so `languages()` can return a `&[Language]`
/// without any allocation.
static GHA_LANGUAGES: &[Language] = &[Language::GitHubActions];

/// Parser for GitHub Actions workflow and composite action files.
///
/// Implements [`LanguageParser`] for `.yml`/`.yaml` files under `.github/`.
/// The parser dispatches on the file path:
/// - Workflow files (`.github/workflows/`) → produce annotation-based job metadata.
/// - Composite action files (`.github/actions/`) → produce file-level imports.
///
/// Both parsers are stateless; creating multiple instances is cheap and safe.
#[derive(Debug)]
pub struct GitHubActionsParser;

impl GitHubActionsParser {
    /// Creates a new `GitHubActionsParser`.
    ///
    /// The parser is stateless; no resources are allocated at construction time.
    pub fn new() -> Self {
        Self
    }
}

impl Default for GitHubActionsParser {
    /// Creates a default `GitHubActionsParser`.
    ///
    /// Equivalent to [`GitHubActionsParser::new`].
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageParser for GitHubActionsParser {
    fn languages(&self) -> &[Language] {
        GHA_LANGUAGES
    }

    /// Parses a GitHub Actions YAML file and returns a [`ParsedFile`].
    ///
    /// Dispatches on `path`:
    /// - Paths containing `.github/workflows/` → [`parse_workflow`]
    /// - All other paths (composite actions) → [`parse_composite_action`]
    ///
    /// On YAML parse failure the function returns an empty `ParsedFile` and
    /// records no diagnostics — invalid YAML is treated as a file with no
    /// imports rather than a hard error, so the pipeline degrades gracefully.
    fn parse(
        &self,
        source: &str,
        path: &RootRelativePath,
        file_id: FileId,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> ParsedFile {
        let path_str = path.as_str();

        let doc: Value = match serde_yaml::from_str(source) {
            Ok(v) => v,
            Err(_) => {
                return ParsedFile {
                    file_id,
                    imports: vec![],
                    exports: vec![],
                    annotations: Annotations::new(),
                };
            }
        };

        if is_workflow_path(path_str) {
            parse_workflow(doc, path_str, file_id, interner)
        } else {
            let action_dir = std::path::Path::new(path_str)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            parse_composite_action(doc, file_id, interner, &action_dir)
        }
    }
}

/// Returns `true` when the path is a workflow file under `.github/workflows/`.
///
/// Used to dispatch between workflow parsing (annotation-based job metadata)
/// and composite action parsing (file-level imports).
fn is_workflow_path(path: &str) -> bool {
    path.contains(".github/workflows/")
}

/// Parses a composite or JS action file and returns file-level imports.
///
/// For composite actions (`runs.using: composite`), walks `runs.steps[].uses`
/// entries. Only local references (starting with `./`) are converted to
/// imports; external action references (e.g. `actions/checkout@v4`) are
/// ignored because they live outside the repo.
///
/// For JS/Node actions (`runs.using` starts with `"node"`), creates a single
/// import edge from the action file to the `runs.main` entry point. The import
/// specifier is resolved relative to `action_dir`. For example, if `action_dir`
/// is `.github/actions/soll` and `runs.main` is `dist/index.js`, the specifier
/// is `.github/actions/soll/dist/index.js`.
///
/// `action_dir` is the directory of the action file (the parent of
/// `action.yml`), used to resolve the `runs.main` path for JS actions.
fn parse_composite_action(
    doc: Value,
    file_id: FileId,
    interner: &mut Interner,
    action_dir: &str,
) -> ParsedFile {
    let runs = doc.get("runs");
    let using = runs
        .and_then(|r| r.get("using"))
        .and_then(|u| u.as_str())
        .unwrap_or_default();

    let mut annotations = Annotations::new();
    let imports = if using.starts_with("node") {
        // JS action: create one import edge to the runs.main entry point.
        let main = runs
            .and_then(|r| r.get("main"))
            .and_then(|m| m.as_str())
            .unwrap_or_default();
        if main.is_empty() {
            vec![]
        } else {
            let specifier = if action_dir.is_empty() {
                main.to_owned()
            } else {
                format!("{}/{}", action_dir, main)
            };
            let id = interner.intern(&specifier);
            vec![ImportRecord {
                all_specifiers_type: false,
                specifier: ModuleSpecifier::new(id),
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: true,
                is_dynamic: false,
                span: Span { start: 0, end: 0 },
            }]
        }
    } else {
        // Composite action (or unknown): extract step-level uses imports.
        let mut imports = extract_step_uses_imports(&doc, interner);
        let mut tokens = RunTokens::default();
        for import in &imports {
            tokens.uses(import.specifier.resolve(interner));
        }
        let (run_paths, unknown_directories) = run_script_paths("action", &doc, None);
        tokens.unknown_directories(unknown_directories);
        for run_path in run_paths {
            tokens.add(&run_path);
            imports.push(side_effect_import(interner, &run_path.specifier));
        }
        tokens.write(&mut annotations);
        imports
    };

    ParsedFile {
        file_id,
        imports,
        exports: vec![],
        annotations,
    }
}

/// Parses a workflow file and produces a single [`ParsedFile`] with annotations.
///
/// Stores all job metadata as four annotations on the file:
/// - `gha.all_jobs` — `Vec<GhaJobInfo>` with full metadata per job
/// - `gha.job_hashes` — `HashMap<String, Vec<u8>>` with BLAKE3 hash per job
/// - `gha.needs_graph` — `HashMap<String, Vec<String>>` with needs deps per job
/// - `gha.job_uses` — `HashMap<String, Vec<String>>` with local action/workflow paths per job
///
/// All local `uses:` references from all jobs are collected as deduplicated
/// file-level imports on the `ParsedFile`.
fn parse_workflow(
    doc: Value,
    workflow_path: &str,
    file_id: FileId,
    interner: &mut Interner,
) -> ParsedFile {
    let jobs_map = match doc.get("jobs").and_then(|j| j.as_mapping()) {
        Some(m) => m,
        None => {
            return ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                annotations: Annotations::new(),
            };
        }
    };

    // Compute shared-key bytes once and reuse for every job's hash.
    let shared_bytes = canonicalize_shared_keys(&doc);
    let workflow_directory = default_working_directory(&doc);

    let mut all_jobs: Vec<GhaJobInfo> = Vec::new();
    let mut job_hashes: HashMap<String, Vec<u8>> = HashMap::new();
    let mut needs_graph: HashMap<String, Vec<String>> = HashMap::new();
    let mut job_uses: HashMap<String, Vec<String>> = HashMap::new();

    // Collect all file-level imports, deduplicating by specifier string.
    let mut seen_specifiers: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut file_imports: Vec<ImportRecord> = Vec::new();
    let mut run_tokens = RunTokens::default();

    for (key_val, job_val) in jobs_map {
        let job_key = match key_val.as_str() {
            Some(k) => k,
            None => continue,
        };

        let mut per_job_uses: Vec<String> = Vec::new();

        // 1. Job-level `uses:` → reusable workflow call (local `./` only).
        if let Some(uses_str) = job_val.get("uses").and_then(|u| u.as_str()) {
            if let Some(specifier) = resolve_local_reusable_workflow(uses_str) {
                per_job_uses.push(specifier.clone());
                run_tokens.uses(&specifier);
                if seen_specifiers.insert(specifier.clone()) {
                    let id = interner.intern(&specifier);
                    file_imports.push(ImportRecord {
                        all_specifiers_type: false,
                        specifier: ModuleSpecifier::new(id),
                        names: vec![],
                        default: None,
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: true,
                        is_dynamic: false,
                        span: Span { start: 0, end: 0 },
                    });
                }
            }
        }

        // 2. Step `uses:` → local composite action imports (deduplicated at file level).
        let step_imports = extract_step_uses_imports(job_val, interner);
        for import in &step_imports {
            let spec_str = import.specifier.resolve(interner).to_owned();
            per_job_uses.push(spec_str.clone());
            run_tokens.uses(&spec_str);
            if seen_specifiers.insert(spec_str) {
                file_imports.push(import.clone());
            }
        }

        let job_directory = default_working_directory(job_val).or(workflow_directory);
        let (run_paths, unknown_directories) = run_script_paths(job_key, job_val, job_directory);
        run_tokens.unknown_directories(unknown_directories);
        let mut listed_uses: std::collections::HashSet<String> =
            per_job_uses.iter().cloned().collect();
        for run_path in run_paths {
            run_tokens.add(&run_path);
            if seen_specifiers.insert(run_path.specifier.clone()) {
                file_imports.push(side_effect_import(interner, &run_path.specifier));
            }
            let candidates = if run_path.node {
                node_script_candidates(&run_path.path, run_path.folder)
            } else {
                Vec::new()
            };
            let marker = (run_path.node && run_path.path.is_empty()).then(|| ".".to_owned());
            for path in std::iter::once(run_path.path)
                .chain(marker)
                .chain(candidates)
            {
                if !path.is_empty() && listed_uses.insert(path.clone()) {
                    per_job_uses.push(path);
                }
            }
        }

        // 3. `needs:` → only stored in annotations, NOT converted to imports.
        let needs_keys = extract_needs_keys(job_val);

        // 4. Collect annotation data for this job.
        all_jobs.push(GhaJobInfo {
            job_key: job_key.to_owned(),
            workflow: workflow_path.to_owned(),
            needs: needs_keys.clone(),
        });

        needs_graph.insert(job_key.to_owned(), needs_keys);

        // 5. Content hash: shared keys + job subtree, BLAKE3-hashed.
        let job_bytes = canonicalize_yaml_value(job_val);
        let mut hash_input = shared_bytes.clone();
        hash_input.extend_from_slice(&job_bytes);
        let hash = blake3::hash(&hash_input);
        job_hashes.insert(job_key.to_owned(), hash.as_bytes().to_vec());

        job_uses.insert(job_key.to_owned(), per_job_uses);
    }

    // Store all four annotations on the ParsedFile.
    let mut annotations = Annotations::new();
    annotations.set(&GHA_ALL_JOBS, &all_jobs);
    annotations.set_map(&GHA_JOB_HASHES, &job_hashes);
    annotations.set_map(&GHA_NEEDS_GRAPH, &needs_graph);
    annotations.set_map(&GHA_JOB_USES, &job_uses);
    run_tokens.write(&mut annotations);

    ParsedFile {
        file_id,
        imports: file_imports,
        exports: vec![],
        annotations,
    }
}

/// Extracts step-level `uses:` imports from either a job node or an action's
/// `runs` subtree.
///
/// Walks `steps[].uses` (or `runs.steps[].uses` for composite actions). Only
/// entries starting with `./` are imported; external references are skipped.
fn extract_step_uses_imports(node: &Value, interner: &mut Interner) -> Vec<ImportRecord> {
    // For composite actions, steps live under `runs.steps`.
    // For workflow jobs, steps live directly under `steps`.
    // Try both paths and use whichever is present.
    let steps_val = node
        .get("steps")
        .or_else(|| node.get("runs").and_then(|r| r.get("steps")));

    let steps = match steps_val.and_then(|s| s.as_sequence()) {
        Some(s) => s,
        None => return vec![],
    };

    let mut imports = Vec::new();
    for step in steps {
        if let Some(uses_str) = step.get("uses").and_then(|u| u.as_str()) {
            if let Some(specifier) = resolve_local_action(uses_str) {
                let id = interner.intern(&specifier);
                imports.push(ImportRecord {
                    all_specifiers_type: false,
                    specifier: ModuleSpecifier::new(id),
                    names: vec![],
                    default: None,
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: true,
                    is_dynamic: false,
                    span: Span { start: 0, end: 0 },
                });
            }
        }
    }
    imports
}

fn side_effect_import(interner: &mut Interner, specifier: &str) -> ImportRecord {
    ImportRecord {
        all_specifiers_type: false,
        specifier: ModuleSpecifier::new(interner.intern(specifier)),
        names: vec![],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: true,
        is_dynamic: false,
        span: Span { start: 0, end: 0 },
    }
}

fn default_working_directory(node: &Value) -> Option<&str> {
    node.get("defaults")
        .and_then(|defaults| defaults.get("run"))
        .and_then(|run| run.get("working-directory"))
        .and_then(Value::as_str)
}

struct RunPath {
    path: String,
    specifier: String,
    named: bool,
    node: bool,
    folder: bool,
}

#[derive(Default)]
struct RunTokens {
    unknown: BTreeSet<String>,
    uses: std::collections::HashSet<String>,
    tokens: BTreeSet<String>,
    named: BTreeSet<String>,
    node: BTreeSet<String>,
}

impl RunTokens {
    fn uses(&mut self, specifier: &str) {
        self.uses.insert(specifier.to_owned());
        self.tokens.remove(specifier);
        self.named.remove(specifier);
        self.node.remove(specifier);
        self.node.remove(&format!("{specifier}/"));
    }

    fn unknown_directories(&mut self, entries: Vec<String>) {
        self.unknown.extend(entries);
    }

    fn add(&mut self, run_path: &RunPath) {
        if self.uses.contains(&run_path.specifier) {
            return;
        }
        self.tokens.insert(run_path.specifier.clone());
        if run_path.named {
            self.named.insert(run_path.specifier.clone());
        }
        if run_path.node {
            let entry = if run_path.folder {
                format!("{}/", run_path.specifier)
            } else {
                run_path.specifier.clone()
            };
            self.node.insert(entry);
        }
    }

    fn write(self, annotations: &mut Annotations) {
        if self.tokens.is_empty() {
            return;
        }
        annotations.set(&GHA_RUN_TOKENS, &self.tokens.into_iter().collect());
        if !self.named.is_empty() {
            annotations.set(&GHA_RUN_NAMED, &self.named.into_iter().collect());
        }
        if !self.node.is_empty() {
            annotations.set(&GHA_RUN_NODE, &self.node.into_iter().collect());
        }
        if !self.unknown.is_empty() {
            annotations.set(
                &GHA_RUN_UNKNOWN_DIRECTORY,
                &self.unknown.into_iter().collect(),
            );
        }
    }
}

const UNKNOWN_SEPARATOR: char = '\u{1f}';

fn run_script_paths(
    job_key: &str,
    node: &Value,
    default_directory: Option<&str>,
) -> (Vec<RunPath>, Vec<String>) {
    let steps = node
        .get("steps")
        .or_else(|| node.get("runs").and_then(|runs| runs.get("steps")))
        .and_then(Value::as_sequence);
    let mut paths: Vec<RunPath> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for (index, step) in steps.into_iter().flatten().enumerate() {
        let directory = match step.get("working-directory") {
            Some(value) => value.as_str(),
            None => default_directory,
        };
        let Some(base) = directory.map_or(Some(Vec::new()), step_base) else {
            continue;
        };
        let Some(run) = step.get("run").and_then(Value::as_str) else {
            continue;
        };
        let exact = directory.is_none_or(is_exact_directory);
        for mut run_path in run_file_paths(run, &base) {
            if !exact {
                if run_path.named || run_path.node {
                    unknown.push(format!(
                        "{job_key}{UNKNOWN_SEPARATOR}{index}{UNKNOWN_SEPARATOR}{}{UNKNOWN_SEPARATOR}{}",
                        directory.unwrap_or_default(),
                        run_path.specifier
                    ));
                }
                run_path.named = false;
                run_path.node = false;
            }
            match paths
                .iter_mut()
                .find(|known| known.specifier == run_path.specifier)
            {
                Some(known) => {
                    known.named |= run_path.named;
                    if run_path.node {
                        known.folder = if known.node {
                            known.folder && run_path.folder
                        } else {
                            run_path.folder
                        };
                        known.node = true;
                    }
                }
                None => paths.push(run_path),
            }
        }
    }
    (paths, unknown)
}

type Base = Vec<String>;

const INTERPRETERS: [&str; 6] = ["bash", "sh", "node", "python", "python3", "nodejs"];

#[derive(Default)]
struct Word {
    text: String,
    quoted: bool,
    nested: Vec<String>,
}

enum Token {
    Word(Word),
    Redirect { output: bool },
    NextCommand,
    Open,
    Close,
}

struct Scan {
    bases: Vec<Base>,
    subshells: Vec<Vec<Base>>,
    pushed: Vec<Vec<Base>>,
}

fn run_file_paths(run: &str, base: &[String]) -> Vec<RunPath> {
    let mut paths = Vec::new();
    let joined = strip_heredocs(run).replace("\\\n", "");
    scan_commands(&joined, vec![base.to_vec()], &mut paths);
    paths
}

fn scan_commands(text: &str, bases: Vec<Base>, paths: &mut Vec<RunPath>) {
    let mut scan = Scan {
        bases,
        subshells: Vec::new(),
        pushed: Vec::new(),
    };
    let mut at_command = true;
    let mut script_expected = false;
    let mut expected = Expected::Nothing;
    let mut after_test = false;
    let mut runs_node = false;
    let mut runs_shell = false;
    let mut redirected = false;
    let mut tokens = shell_tokens(text).into_iter().peekable();
    while let Some(token) = tokens.next() {
        if !matches!(token, Token::Word(_) | Token::Redirect { .. }) {
            redirected = false;
        }
        match token {
            Token::Redirect { output } => redirected = output,
            Token::Word(word) if std::mem::take(&mut redirected) => {
                scan_nested(&word, &scan, paths);
                scan.add_file_token(&word.text, false, false, paths);
            }
            Token::NextCommand => {
                at_command = true;
                script_expected = false;
            }
            Token::Open => {
                scan.subshells.push(scan.bases.clone());
                at_command = true;
                script_expected = false;
            }
            Token::Close => {
                if let Some(outer) = scan.subshells.pop() {
                    scan.bases = outer;
                }
                at_command = true;
                script_expected = false;
            }
            Token::Word(word) => {
                scan_nested(&word, &scan, paths);
                let plain = !word.quoted && word.nested.is_empty();
                let literal = word.nested.is_empty()
                    && (!word.quoted
                        || !word.text.contains('$')
                        || workspace_rest(&word.text).is_some());
                if at_command && plain {
                    match word.text.as_str() {
                        "cd" | "pushd" => {
                            let target = match tokens.next_if(|next| matches!(next, Token::Word(_)))
                            {
                                Some(Token::Word(target)) => {
                                    scan_nested(&target, &scan, paths);
                                    Some(target.text)
                                }
                                _ => None,
                            };
                            if word.text == "pushd" {
                                scan.pushed.push(scan.bases.clone());
                            }
                            scan.change_directory(target.as_deref());
                            at_command = false;
                            continue;
                        }
                        "popd" => {
                            if let Some(outer) = scan.pushed.pop() {
                                scan.bases = outer;
                            }
                            at_command = false;
                            continue;
                        }
                        "then" | "do" | "else" | "elif" | "if" | "while" | "until" | "{" | "!" => {
                            continue
                        }
                        _ => {}
                    }
                }
                let mut named = at_command && plain && word.text.starts_with("./");
                let mut node = false;
                if at_command && plain && INTERPRETERS.contains(&word.text.as_str()) {
                    script_expected = true;
                    expected = Expected::Nothing;
                    after_test = false;
                    runs_node = matches!(word.text.as_str(), "node" | "nodejs");
                    runs_shell = matches!(word.text.as_str(), "bash" | "sh");
                } else if script_expected && !at_command {
                    let is_option = word.text.starts_with('-');
                    match std::mem::replace(&mut expected, Expected::Nothing) {
                        Expected::Skip => {}
                        Expected::Module { path_is_file } => {
                            let is_path = ["./", "../", "/"]
                                .iter()
                                .any(|prefix| word.text.starts_with(prefix));
                            named = plain && (is_path || word.text.contains('/'));
                            node = literal && path_is_file && is_path;
                        }
                        Expected::File => named = plain,
                        Expected::ShellName if SHELL_OPTION_NAMES.contains(&word.text.as_str()) => {
                        }
                        Expected::ShellName | Expected::Nothing if is_option => {
                            let option = word.text.as_str();
                            if runs_node && option == "--test" {
                                after_test = true;
                            }
                            script_expected = !matches!(option, "-c" | "-m" | "-e" | "-p");
                            expected = if runs_shell && ends_with_o_option(option) {
                                Expected::ShellName
                            } else if runs_node {
                                node_option_value(option)
                            } else {
                                Expected::Nothing
                            };
                        }
                        Expected::ShellName | Expected::Nothing => {
                            named = plain;
                            node = literal && runs_node && !after_test;
                            script_expected = after_test;
                        }
                    }
                }
                at_command = false;
                scan.add_file_token(&word.text, named, node, paths);
            }
        }
    }
}

fn scan_nested(word: &Word, scan: &Scan, paths: &mut Vec<RunPath>) {
    for nested in &word.nested {
        scan_commands(nested, scan.bases.clone(), paths);
    }
}

impl Scan {
    fn change_directory(&mut self, target: Option<&str>) {
        let moved = target.and_then(|target| match workspace_rest(target) {
            Some("") => Some(vec![Vec::new()]),
            Some(rest) if is_file_token(rest) => join_segments(&[], rest).map(|base| vec![base]),
            Some(_) => None,
            None if is_file_token(target) => {
                let moved: Vec<Base> = self
                    .bases
                    .iter()
                    .filter_map(|base| join_segments(base, target))
                    .collect();
                (!moved.is_empty()).then_some(moved)
            }
            None => None,
        });
        match moved {
            Some(moved) => self.bases = moved,
            None if !self.bases.contains(&Vec::new()) => self.bases.push(Vec::new()),
            None => {}
        }
    }

    fn add_file_token(&self, text: &str, named: bool, node: bool, paths: &mut Vec<RunPath>) {
        let root = [Vec::new()];
        let (token, bases) = match workspace_rest(text) {
            Some(rest) => (rest, &root[..]),
            None => (text, &self.bases[..]),
        };
        let folder = is_folder_token(token);
        let token_is_path = is_file_token(token) || (node && is_dot_folder(token));
        if token_is_path {
            paths.extend(bases.iter().filter_map(|base| {
                join_inside_repository(base, token)
                    .or_else(|| (node && folder).then(|| root_folder(base, token)).flatten())
                    .map(|run_path| RunPath {
                        named: named && !text.contains('$'),
                        node: node && (workspace_rest(text).is_some() || !text.contains('$')),
                        folder: node && folder,
                        ..run_path
                    })
            }));
        }
    }
}

fn is_dot_folder(token: &str) -> bool {
    token.split('/').all(|part| matches!(part, "" | "." | ".."))
}

fn is_folder_token(token: &str) -> bool {
    token.ends_with('/')
        || token
            .rsplit('/')
            .next()
            .is_some_and(|last| matches!(last, "." | ".."))
}

fn root_folder(base: &[String], token: &str) -> Option<RunPath> {
    let segments = join_segments(base, token)?;
    if !segments.is_empty() {
        return None;
    }
    Some(RunPath {
        path: String::new(),
        specifier: ".".to_owned(),
        named: false,
        node: false,
        folder: false,
    })
}

fn workspace_rest(text: &str) -> Option<&str> {
    const ROOTS: [&str; 3] = [
        "$GITHUB_WORKSPACE",
        "${GITHUB_WORKSPACE}",
        "$(git rev-parse --show-toplevel)",
    ];
    let after_root = match text.strip_prefix("${{") {
        Some(expression) => {
            let end = expression.find("}}")?;
            (expression[..end].trim() == "github.workspace").then(|| &expression[end + 2..])
        }
        None => ROOTS.iter().find_map(|root| text.strip_prefix(root)),
    }?;
    match after_root.strip_prefix('/') {
        Some(inner) => Some(inner),
        None if after_root.is_empty() => Some(after_root),
        None => None,
    }
}

fn strip_heredocs(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    let mut quote: Option<char> = None;
    let mut pending: Vec<(String, bool)> = Vec::new();
    while index < chars.len() {
        let c = chars[index];
        if c == '\n' && quote.is_none() && !pending.is_empty() {
            out.push('\n');
            index = skip_heredoc_bodies(&chars, index + 1, &mut pending);
            continue;
        }
        match quote {
            Some(open) => {
                if c == '\\' && open == '"' {
                    out.push(c);
                    index += 1;
                    if let Some(escaped) = chars.get(index) {
                        out.push(*escaped);
                    }
                } else {
                    out.push(c);
                    if c == open {
                        quote = None;
                    }
                }
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    out.push(c);
                }
                '\\' => {
                    out.push(c);
                    index += 1;
                    if let Some(escaped) = chars.get(index) {
                        out.push(*escaped);
                    }
                }
                '#' if index == 0 || chars[index - 1].is_whitespace() => {
                    while index < chars.len() && chars[index] != '\n' {
                        out.push(chars[index]);
                        index += 1;
                    }
                    continue;
                }
                '<' if chars.get(index + 1) == Some(&'<')
                    && chars.get(index + 2) != Some(&'<')
                    && index.checked_sub(1).and_then(|before| chars.get(before)) != Some(&'<') =>
                {
                    if let Some((end, delimiter, indented)) = heredoc_operator(&chars, index) {
                        if heredoc_terminator_exists(&chars, index, &delimiter, indented) {
                            pending.push((delimiter, indented));
                            out.push(' ');
                            index = end;
                            continue;
                        }
                    }
                    out.push(c);
                }
                _ => out.push(c),
            },
        }
        index += 1;
    }
    out
}

fn heredoc_operator(chars: &[char], start: usize) -> Option<(usize, String, bool)> {
    let mut index = start + 2;
    let indented = chars.get(index) == Some(&'-');
    if indented {
        index += 1;
    }
    while matches!(chars.get(index), Some(' ' | '\t')) {
        index += 1;
    }
    let mut delimiter = String::new();
    let quote = chars
        .get(index)
        .copied()
        .filter(|c| matches!(c, '\'' | '"'));
    if quote.is_some() || chars.get(index) == Some(&'\\') {
        index += 1;
    }
    while let Some(c) = chars.get(index) {
        if c.is_ascii_alphanumeric() || *c == '_' {
            delimiter.push(*c);
            index += 1;
        } else {
            break;
        }
    }
    if let Some(open) = quote {
        if chars.get(index) != Some(&open) {
            return None;
        }
        index += 1;
    }
    (!delimiter.is_empty()).then_some((index, delimiter, indented))
}

fn heredoc_terminator_exists(
    chars: &[char],
    operator: usize,
    delimiter: &str,
    indented: bool,
) -> bool {
    let rest: String = chars[operator..].iter().collect();
    rest.split('\n')
        .skip(1)
        .any(|line| heredoc_line_ends(line, delimiter, indented))
}

fn heredoc_line_ends(line: &str, delimiter: &str, indented: bool) -> bool {
    let line = line.trim_end_matches('\r');
    let line = if indented {
        line.trim_start_matches('\t')
    } else {
        line
    };
    line == delimiter
}

fn skip_heredoc_bodies(
    chars: &[char],
    mut index: usize,
    pending: &mut Vec<(String, bool)>,
) -> usize {
    for (delimiter, indented) in pending.drain(..) {
        while index < chars.len() {
            let end = chars[index..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(chars.len(), |offset| index + offset);
            let line: String = chars[index..end].iter().collect();
            index = (end + 1).min(chars.len());
            if heredoc_line_ends(&line, &delimiter, indented) {
                break;
            }
        }
    }
    index
}

fn shell_tokens(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut word: Option<Word> = None;
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        let next = chars.get(index + 1).copied();
        let mut flush = true;
        match c {
            '\'' | '"' => {
                let end = closing_quote(&chars, index);
                let inner: String = chars[index + 1..end].iter().collect();
                let current = word.get_or_insert_with(Word::default);
                current.quoted = true;
                current.text.push_str(&inner);
                if inner.contains(|c: char| c.is_whitespace() || ";&|()`".contains(c)) {
                    current.nested.push(inner);
                }
                index = end;
                flush = false;
            }
            '\\' => {
                if let Some(escaped) = next {
                    word.get_or_insert_with(Word::default).text.push(escaped);
                    index += 1;
                }
                flush = false;
            }
            '$' if next == Some('(') => {
                let end = matching(&chars, index + 1, '(', ')');
                let current = word.get_or_insert_with(Word::default);
                current
                    .text
                    .extend(&chars[index..=end.min(chars.len() - 1)]);
                current.nested.push(chars[index + 2..end].iter().collect());
                index = end;
                flush = false;
            }
            '$' if next == Some('{') => {
                let end = matching(&chars, index + 1, '{', '}');
                let current = word.get_or_insert_with(Word::default);
                current
                    .text
                    .extend(&chars[index..=end.min(chars.len() - 1)]);
                index = end;
                flush = false;
            }
            '`' => {
                let end = chars[index + 1..]
                    .iter()
                    .position(|c| *c == '`')
                    .map_or(chars.len(), |offset| index + 1 + offset);
                let current = word.get_or_insert_with(Word::default);
                current
                    .text
                    .extend(&chars[index..=end.min(chars.len() - 1)]);
                current.nested.push(chars[index + 1..end].iter().collect());
                index = end;
                flush = false;
            }
            '#' if word.is_none() => {
                while index + 1 < chars.len() && chars[index + 1] != '\n' {
                    index += 1;
                }
                flush = false;
            }
            '&' if next == Some('>') => {
                finish_word(&mut word, &mut tokens);
                index += redirect_length(&chars, index + 1);
                tokens.push(Token::Redirect { output: true });
                flush = false;
            }
            '\n' | ';' | '&' | '|' => {
                finish_word(&mut word, &mut tokens);
                tokens.push(Token::NextCommand);
                flush = false;
            }
            '(' => {
                finish_word(&mut word, &mut tokens);
                tokens.push(Token::Open);
                flush = false;
            }
            ')' => {
                finish_word(&mut word, &mut tokens);
                tokens.push(Token::Close);
                flush = false;
            }
            '<' | '>' if next == Some('(') => {}
            '<' | '>' => {
                let is_descriptor = word.as_ref().is_some_and(|word| {
                    !word.quoted
                        && !word.text.is_empty()
                        && word.text.chars().all(|c| c.is_ascii_digit())
                });
                if is_descriptor {
                    word = None;
                } else {
                    finish_word(&mut word, &mut tokens);
                }
                tokens.push(Token::Redirect { output: c == '>' });
                index += redirect_length(&chars, index) - 1;
                flush = false;
            }
            c if c.is_whitespace() => {}
            c => {
                word.get_or_insert_with(Word::default).text.push(c);
                flush = false;
            }
        }
        if flush {
            finish_word(&mut word, &mut tokens);
        }
        index += 1;
    }
    finish_word(&mut word, &mut tokens);
    tokens
}

fn redirect_length(chars: &[char], start: usize) -> usize {
    let mut length = 1;
    while matches!(chars.get(start + length), Some('<' | '>' | '&' | '|')) {
        length += 1;
    }
    length
}

fn finish_word(word: &mut Option<Word>, tokens: &mut Vec<Token>) {
    if let Some(word) = word.take() {
        tokens.push(Token::Word(word));
    }
}

fn closing_quote(chars: &[char], start: usize) -> usize {
    let quote = chars[start];
    let mut index = start + 1;
    while index < chars.len() && chars[index] != quote {
        index += if quote == '"' && chars[index] == '\\' {
            2
        } else {
            1
        };
    }
    index.min(chars.len())
}

fn matching(chars: &[char], start: usize, open: char, close: char) -> usize {
    let mut depth = 0;
    for (offset, c) in chars[start..].iter().enumerate() {
        if *c == open {
            depth += 1;
        } else if *c == close {
            depth -= 1;
            if depth == 0 {
                return start + offset;
            }
        }
    }
    chars.len()
}

fn is_file_token(token: &str) -> bool {
    !token.is_empty()
        && !token.starts_with('/')
        && !token.starts_with('-')
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-'))
}

#[derive(Clone, Copy)]
enum Expected {
    Nothing,
    Skip,
    Module { path_is_file: bool },
    File,
    ShellName,
}

const SHELL_OPTION_NAMES: [&str; 27] = [
    "allexport",
    "braceexpand",
    "emacs",
    "errexit",
    "errtrace",
    "functrace",
    "hashall",
    "histexpand",
    "history",
    "ignoreeof",
    "interactive-comments",
    "keyword",
    "monitor",
    "noclobber",
    "noexec",
    "noglob",
    "nolog",
    "notify",
    "nounset",
    "onecmd",
    "physical",
    "pipefail",
    "posix",
    "privileged",
    "verbose",
    "vi",
    "xtrace",
];

fn node_option_value(option: &str) -> Expected {
    match option {
        "-r" | "--require" => Expected::Module { path_is_file: true },
        "--import" | "--loader" | "--experimental-loader" | "--test-reporter" => Expected::Module {
            path_is_file: false,
        },
        "--env-file" => Expected::File,
        "-C"
        | "--conditions"
        | "--title"
        | "--input-type"
        | "--disable-warning"
        | "--test-name-pattern"
        | "--test-skip-pattern"
        | "--test-concurrency"
        | "--test-timeout"
        | "--test-shard"
        | "--test-reporter-destination"
        | "--watch-path"
        | "--env-file-if-exists" => Expected::Skip,
        _ => Expected::Nothing,
    }
}

fn ends_with_o_option(option: &str) -> bool {
    option.len() > 1
        && option.ends_with('o')
        && option[1..].chars().all(|c| c.is_ascii_alphabetic())
        && option.starts_with('-')
}

fn is_exact_directory(directory: &str) -> bool {
    match workspace_rest(directory) {
        Some(rest) => rest.is_empty() || is_file_token(rest),
        None => !directory.contains('$'),
    }
}

fn step_base(directory: &str) -> Option<Base> {
    if let Some(rest) = workspace_rest(directory) {
        return Some(
            join_segments(&[], rest)
                .filter(|_| is_file_token(rest))
                .unwrap_or_default(),
        );
    }
    if directory.contains('$') {
        return Some(Vec::new());
    }
    repository_segments(directory)
}

fn repository_segments(directory: &str) -> Option<Base> {
    if !is_file_token(directory) {
        return None;
    }
    join_segments(&[], directory)
}

fn join_segments(base: &[String], path: &str) -> Option<Base> {
    let mut segments = base.to_vec();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name.to_string()),
        }
    }
    Some(segments)
}

fn join_inside_repository(base: &[String], token: &str) -> Option<RunPath> {
    let segments = join_segments(base, token)?;
    let last = segments.last()?;
    if last.chars().all(|c| c == '.') {
        return None;
    }
    let path = segments.join("/");
    let specifier = if base.is_empty() || token != last {
        path.clone()
    } else {
        format!("{}/./{last}", base.join("/"))
    };
    Some(RunPath {
        path,
        specifier,
        named: false,
        node: false,
        folder: false,
    })
}

/// Converts a local step `uses:` reference to a canonical `action.yml` path.
///
/// Input: `"./.github/actions/mise"` → Output: `".github/actions/mise/action.yml"`.
///
/// Returns `None` for external references (those not starting with `./`).
fn resolve_local_action(uses: &str) -> Option<String> {
    if !uses.starts_with("./") {
        return None;
    }
    // Strip leading `./` to get `".github/actions/mise"`.
    let without_dot_slash = &uses[2..];
    Some(format!("{}/action.yml", without_dot_slash))
}

/// Converts a local job-level `uses:` reference to a reusable workflow path.
///
/// Input: `"./.github/workflows/deploy.yml"` → Output: `".github/workflows/deploy.yml"`.
///
/// Returns `None` for external references (those not starting with `./`).
fn resolve_local_reusable_workflow(uses: &str) -> Option<String> {
    if !uses.starts_with("./") {
        return None;
    }
    // Strip leading `./` to get the relative path.
    Some(uses[2..].to_owned())
}

/// Extracts raw `needs:` job keys from a workflow job YAML node.
///
/// `needs:` can be a string (`needs: scope`) or a sequence (`needs: [scope, build]`).
/// Returns an empty `Vec` when the key is absent.
fn extract_needs_keys(job_val: &Value) -> Vec<String> {
    let needs_val = match job_val.get("needs") {
        Some(v) => v,
        None => return vec![],
    };

    if let Some(s) = needs_val.as_str() {
        vec![s.to_owned()]
    } else if let Some(seq) = needs_val.as_sequence() {
        seq.iter()
            .filter_map(|v| v.as_str().map(|s| s.to_owned()))
            .collect()
    } else {
        vec![]
    }
}

/// Produces deterministic canonical bytes for the workflow-level shared keys.
///
/// Only the keys in [`SHARED_KEYS`] are included. The output is the
/// canonicalized YAML for a mapping containing just those keys, sorted by key
/// name. This is combined with each job's canonical bytes to form the
/// `content_hash_input` for structural diffing.
///
/// This function is `pub(crate)` so Task 5's structural diff module can reuse it.
pub(crate) fn canonicalize_shared_keys(doc: &Value) -> Vec<u8> {
    let mut pairs: Vec<(&str, &Value)> = SHARED_KEYS
        .iter()
        .filter_map(|&k| doc.get(k).map(|v| (k, v)))
        .collect();
    // Sort by key for determinism (SHARED_KEYS ordering is already sorted
    // alphabetically, but explicit sort makes the contract clear).
    pairs.sort_by_key(|(k, _)| *k);

    let mut out = Vec::new();
    for (k, v) in pairs {
        // Key bytes + null separator.
        out.extend_from_slice(k.as_bytes());
        out.push(0u8);
        out.extend_from_slice(&canonicalize_yaml_value(v));
        out.push(0u8);
    }
    out
}

/// Produces deterministic canonical bytes for an arbitrary YAML value.
///
/// - **Mappings** are serialized with keys sorted lexicographically, then
///   recursed. This ensures that `{b: 1, a: 2}` and `{a: 2, b: 1}` produce
///   the same bytes.
/// - **Sequences** preserve insertion order and recurse into each element.
/// - **Scalars** use the YAML debug representation.
///
/// This function is `pub(crate)` so Task 5's structural diff module can reuse it.
pub(crate) fn canonicalize_yaml_value(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    canonicalize_into(value, &mut out);
    out
}

/// Recursive helper for [`canonicalize_yaml_value`].
///
/// Writes canonical bytes for `value` into `out` using a simple
/// length-prefixed scheme:
/// - `M<n>` followed by `n` sorted key-value pairs for mappings.
/// - `S<n>` followed by `n` elements for sequences.
/// - `V<len>:<text>` for scalars.
/// - `N` for null.
fn canonicalize_into(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => {
            out.push(b'N');
        }
        Value::Bool(b) => {
            out.push(b'V');
            out.extend_from_slice(if *b { b"true" } else { b"false" });
            out.push(0u8);
        }
        Value::Number(n) => {
            out.push(b'V');
            out.extend_from_slice(n.to_string().as_bytes());
            out.push(0u8);
        }
        Value::String(s) => {
            out.push(b'V');
            out.extend_from_slice(s.as_bytes());
            out.push(0u8);
        }
        Value::Sequence(seq) => {
            out.push(b'S');
            // Length prefix as varint (simple u64 LE for clarity).
            out.extend_from_slice(&(seq.len() as u64).to_le_bytes());
            for elem in seq {
                canonicalize_into(elem, out);
            }
        }
        Value::Mapping(map) => {
            out.push(b'M');
            out.extend_from_slice(&(map.len() as u64).to_le_bytes());
            // Sort keys for determinism.
            let mut pairs: Vec<(&Value, &Value)> = map.iter().collect();
            pairs.sort_by(|(a, _), (b, _)| {
                let a_str = value_to_sort_key(a);
                let b_str = value_to_sort_key(b);
                a_str.cmp(&b_str)
            });
            for (k, v) in pairs {
                canonicalize_into(k, out);
                canonicalize_into(v, out);
            }
        }
        Value::Tagged(tagged) => {
            // Treat tagged values the same as their inner value for hashing.
            canonicalize_into(&tagged.value, out);
        }
    }
}

/// Converts a YAML value to a string suitable for sort-key comparison.
///
/// Used when sorting mapping keys in [`canonicalize_into`]. Non-string keys
/// (uncommon in YAML) fall back to an empty string so they sort consistently.
fn value_to_sort_key(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}
