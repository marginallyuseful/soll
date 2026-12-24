use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use crate::trace_audit::{
    is_manifest, repository_paths, AuditReport, TraceKind, TraceRecord, TRACE_EXTENSION,
};
use serde::Serialize;

/// The name of the file in the trace directory that lists the test files of a
/// batched run, one absolute path on each line.
pub const TEST_LIST_FILE: &str = "tests.txt";

/// Writes the test list that the tracer reads from the trace directory `dir`.
pub fn write_test_list(dir: &Path, tests: &[PathBuf]) -> Result<(), String> {
    let mut text = String::new();
    for test in tests {
        text.push_str(&test.to_string_lossy());
        text.push('\n');
    }
    std::fs::write(dir.join(TEST_LIST_FILE), text)
        .map_err(|e| format!("cannot write the test list: {e}"))
}

/// Reads each `*.jsonl` file of `dir` in file name order and keeps the order of
/// the lines of each file. A line that does not parse is skipped. A missing
/// directory gives no records.
pub fn read_trace_in_order(dir: &Path) -> Vec<TraceRecord> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some(TRACE_EXTENSION))
        .collect();
    files.sort();
    let mut records = Vec::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        records.extend(
            text.lines()
                .filter_map(|line| serde_json::from_str::<TraceRecord>(line).ok()),
        );
    }
    records
}

/// Splits the records of a batched run into one list for each entry of `tests`.
///
/// `tests` holds repository paths and the result has the same order. The rules:
///
/// - A process or worker thread that wrote a `test` record is a unit of the
///   test files that it ran. A record belongs to the test file of the last
///   `test` record of its unit. A record before the first `test` record
///   comes from the setup of the unit and belongs to each test file of it.
/// - A unit without a `test` record is shared, for example the main process of
///   a test runner. Its records go to each test file.
/// - A shared `read` of a file that a unit evaluated as a module goes only to
///   the test files of that unit. A test runner that transforms the sources in
///   its main process reads each source there for the worker that runs it. A
///   manifest or lockfile stays shared.
pub fn split_by_test(
    records: &[TraceRecord],
    roots: &[PathBuf],
    tests: &[String],
) -> Vec<Vec<TraceRecord>> {
    let mut units: BTreeMap<(u32, u32), Vec<&TraceRecord>> = BTreeMap::new();
    for record in records {
        units
            .entry((record.pid, record.tid))
            .or_default()
            .push(record);
    }
    let started_test = |record: &TraceRecord| -> Option<usize> {
        if record.kind != TraceKind::Test {
            return None;
        }
        let paths = repository_paths(roots, &record.path);
        tests.iter().position(|test| paths.contains(test))
    };
    let mut per_test: Vec<Vec<TraceRecord>> = vec![Vec::new(); tests.len()];
    let mut shared: Vec<&TraceRecord> = Vec::new();
    for unit in units.values() {
        let mut unit_tests: Vec<usize> = Vec::new();
        for index in unit.iter().filter_map(|record| started_test(record)) {
            if !unit_tests.contains(&index) {
                unit_tests.push(index);
            }
        }
        if unit_tests.is_empty() {
            shared.extend(unit);
            continue;
        }
        let mut current: Option<usize> = None;
        for record in unit {
            if record.kind == TraceKind::Test {
                current = started_test(record).or(current);
            } else if let Some(index) = current {
                per_test[index].push((*record).clone());
            } else {
                for &index in &unit_tests {
                    per_test[index].push((*record).clone());
                }
            }
        }
    }
    let evaluated: HashSet<String> = per_test
        .iter()
        .flatten()
        .filter(|record| record.kind == TraceKind::Module)
        .flat_map(|record| repository_paths(roots, &record.path))
        .collect();
    for record in shared {
        let is_source_read = record.kind == TraceKind::Read
            && repository_paths(roots, &record.path)
                .iter()
                .any(|path| evaluated.contains(path) && !is_manifest(Path::new(path)));
        if record.kind == TraceKind::Test || is_source_read {
            continue;
        }
        for list in &mut per_test {
            list.push(record.clone());
        }
    }
    per_test
}

/// The `data` of the JSON envelope of a batched audit: one report for each test
/// file, in the order of the `--test` options.
#[derive(Debug, Serialize)]
pub struct AuditBatchData {
    /// The reports, one for each test file.
    pub reports: Vec<AuditReport>,
}
