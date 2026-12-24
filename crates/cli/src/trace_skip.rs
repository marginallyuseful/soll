use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use soll_facts::types::ContentHash;
use soll_lockfile::manifest::classify;
use soll_store::trace_store::{
    read_all_entries, remove_entry, write_entry, InputKind, TraceEntry, TraceInput,
};

use crate::affected::AffectedData;
use crate::trace_audit::{miss_class, repository_paths, MissClass, TraceKind, TraceRecord};

/// Why a test file is in the trace-based selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SelectionReason {
    /// The static graph selects the test.
    Static,
    /// A traced input of the test has another hash than at the traced run.
    TraceChanged,
    /// The store has no trace of the test.
    Untraced,
}

/// Which rules decide the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMode {
    /// The static answer and the trace rule together.
    Union,
    /// The trace rule alone: a test runs when an input changed or it is untraced.
    TraceOnly,
}

/// A selected test file with its reasons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestSelection {
    /// The repository path of the test file.
    pub path: String,
    /// The reasons that select the test, sorted.
    pub reasons: Vec<SelectionReason>,
    /// The traced inputs that changed, sorted. Empty without `trace-changed`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_inputs: Vec<String>,
}

/// The payload of `affected` with a trace option: the usual fields and the
/// selected tests.
#[derive(Debug, Serialize)]
pub struct TracedAffectedData {
    /// The usual `affected` payload.
    #[serde(flatten)]
    pub affected: AffectedData,
    /// The selected test files, sorted by path.
    pub tests: Vec<TestSelection>,
}

impl From<InputKind> for TraceKind {
    fn from(kind: InputKind) -> Self {
        match kind {
            InputKind::Module => TraceKind::Module,
            InputKind::Read => TraceKind::Read,
            InputKind::Readdir => TraceKind::Readdir,
        }
    }
}

fn input_kind(kind: TraceKind) -> Option<InputKind> {
    match kind {
        TraceKind::Module => Some(InputKind::Module),
        TraceKind::Read => Some(InputKind::Read),
        TraceKind::Readdir => Some(InputKind::Readdir),
        TraceKind::Unsupported | TraceKind::Test => None,
    }
}

fn is_listing(kinds: &[InputKind]) -> bool {
    kinds.iter().all(|kind| *kind == InputKind::Readdir)
}

/// Hashes a repository path as it is now: the content of a file, or the sorted
/// listing of a directory when `listing` is set. A path that cannot be read
/// has the hash of an absent path.
pub fn hash_path(root: &Path, path: &str, listing: bool) -> [u8; 8] {
    let full = root.join(path);
    let bytes = if listing {
        std::fs::read_dir(&full).ok().map(|entries| {
            let mut names: Vec<String> = entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names.join("\n").into_bytes()
        })
    } else {
        std::fs::read(&full).ok()
    };
    match bytes {
        Some(bytes) => ContentHash::from_bytes(&bytes).0,
        None => ContentHash::from_bytes(b"soll-trace-absent").0,
    }
}

fn is_ignored(path: &str) -> bool {
    path.split('/').any(|part| part == ".git") || path.contains(".timestamp-")
}

fn root_lockfiles(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter(|entry| classify(&entry.path()).is_some_and(|kind| kind.is_lockfile()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// Builds the entry of a traced run. The inputs are the repository paths of
/// the records, the test file and the lockfiles of the repository root.
pub fn entry_from_records(
    root: &Path,
    roots: &[PathBuf],
    test: &str,
    records: &[TraceRecord],
) -> TraceEntry {
    let mut kinds: BTreeMap<String, BTreeSet<InputKind>> = BTreeMap::new();
    for record in records {
        let Some(kind) = input_kind(record.kind) else {
            continue;
        };
        for path in repository_paths(roots, &record.path) {
            if !is_ignored(&path) {
                kinds.entry(path).or_default().insert(kind);
            }
        }
    }
    kinds
        .entry(test.to_owned())
        .or_default()
        .insert(InputKind::Read);
    for lockfile in root_lockfiles(root) {
        kinds.entry(lockfile).or_default().insert(InputKind::Read);
    }
    let inputs = kinds
        .into_iter()
        .map(|(path, kinds)| {
            let kinds: Vec<InputKind> = kinds.into_iter().collect();
            TraceInput {
                hash: hash_path(root, &path, is_listing(&kinds)),
                path,
                kinds,
            }
        })
        .collect();
    TraceEntry::new(test.to_owned(), inputs)
}

/// Stores the trace of a run that `passed` with a complete trace, and removes
/// the stored trace otherwise, so that the test is untraced until a run passes.
/// Returns the number of stored inputs.
pub fn record_run(
    root: &Path,
    roots: &[PathBuf],
    test: &str,
    passed: bool,
    records: &[TraceRecord],
) -> io::Result<usize> {
    if !passed {
        remove_entry(root, test)?;
        return Ok(0);
    }
    let entry = entry_from_records(root, roots, test, records);
    write_entry(root, &entry)?;
    Ok(entry.inputs.len())
}

/// Removes the stored trace of each test, so that each test is untraced.
pub fn forget_tests(root: &Path, tests: &[String]) -> io::Result<()> {
    tests.iter().try_for_each(|test| remove_entry(root, test))
}

fn has_test_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.contains(".test.") || name.contains(".spec.")
}

struct CurrentHashes<'a> {
    root: &'a Path,
    cache: HashMap<(String, bool), [u8; 8]>,
}

impl CurrentHashes<'_> {
    fn of(&mut self, path: &str, listing: bool) -> [u8; 8] {
        *self
            .cache
            .entry((path.to_owned(), listing))
            .or_insert_with(|| hash_path(self.root, path, listing))
    }
}

fn changed_inputs(entry: &TraceEntry, current: &mut CurrentHashes<'_>) -> Vec<String> {
    entry
        .inputs
        .iter()
        .filter(|input| {
            let kinds: Vec<TraceKind> = input.kinds.iter().map(|kind| (*kind).into()).collect();
            miss_class(&input.path, &kinds) != MissClass::Discovery
        })
        .filter(|input| current.of(&input.path, is_listing(&input.kinds)) != input.hash)
        .map(|input| input.path.clone())
        .collect()
}

/// Applies the skip rule to the test files of the graph.
///
/// A test file is a graph path with `.test.` or `.spec.` in its name, or a
/// graph path with a stored trace. A test is selected when the static answer
/// selects it (union mode only), when a traced input that is not a directory
/// listing has another hash now, or when it has no trace. The result is
/// sorted by path.
pub fn select_tests<'a>(
    root: &Path,
    graph_paths: impl IntoIterator<Item = &'a str>,
    static_selected: &HashSet<String>,
    mode: SelectionMode,
) -> io::Result<Vec<TestSelection>> {
    let paths: BTreeSet<&str> = graph_paths.into_iter().collect();
    let stored: HashMap<String, TraceEntry> = read_all_entries(root)?
        .into_iter()
        .map(|entry| (entry.test.clone(), entry))
        .collect();
    let mut current = CurrentHashes {
        root,
        cache: HashMap::new(),
    };
    let mut selected = Vec::new();
    for path in paths {
        let entry = stored.get(path);
        if entry.is_none() && !has_test_name(path) {
            continue;
        }
        let mut reasons = Vec::new();
        let mut changed = Vec::new();
        if mode == SelectionMode::Union && static_selected.contains(path) {
            reasons.push(SelectionReason::Static);
        }
        match entry {
            None => reasons.push(SelectionReason::Untraced),
            Some(entry) => {
                changed = changed_inputs(entry, &mut current);
                if !changed.is_empty() {
                    reasons.push(SelectionReason::TraceChanged);
                }
            }
        }
        if !reasons.is_empty() {
            reasons.sort();
            selected.push(TestSelection {
                path: path.to_owned(),
                reasons,
                changed_inputs: changed,
            });
        }
    }
    Ok(selected)
}
