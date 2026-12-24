use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use crate::trace_audit::{
    is_manifest, repository_paths, root_relative_paths, AuditReport, TraceKind, TraceRecord,
    TRACE_EXTENSION,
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
///   its main process reads each source there for the worker that runs it.
/// - A shared read of the `package.json` of a dependency in `node_modules`
///   goes only to the test files that evaluated a module of that package. A
///   package that a shared unit loaded, such as the test runner, a package that
///   no test file evaluated, and any other manifest or lockfile stay shared.
pub fn split_by_test(
    records: &[TraceRecord],
    roots: &[PathBuf],
    tests: &[String],
) -> Vec<Vec<TraceRecord>> {
    let units = group_units(records);
    let started_test = |record: &TraceRecord| started_test(record, roots, tests);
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
    let evaluated_by_test: Vec<HashSet<String>> = per_test
        .iter()
        .map(|list| module_paths(list.iter(), roots))
        .collect();
    let evaluated: HashSet<&String> = evaluated_by_test.iter().flatten().collect();
    let shared_modules = module_paths(shared.iter().copied(), roots);
    for record in shared {
        if record.kind == TraceKind::Test {
            continue;
        }
        let paths = repository_paths(roots, &record.path);
        let is_read = record.kind == TraceKind::Read;
        let is_manifest_read = is_read && paths.iter().any(|path| is_manifest(Path::new(path)));
        if is_read
            && !is_manifest_read
            && root_relative_paths(roots, &record.path)
                .iter()
                .any(|path| evaluated.contains(path))
        {
            continue;
        }
        if is_manifest_read {
            let package_dirs: Vec<String> = root_relative_paths(roots, &record.path)
                .iter()
                .filter_map(|path| dependency_dir(path))
                .collect();
            let in_package =
                |module: &String| package_dirs.iter().any(|dir| module.starts_with(dir));
            if evaluated.iter().any(|module| in_package(module))
                && !shared_modules.iter().any(in_package)
            {
                for (list, modules) in per_test.iter_mut().zip(&evaluated_by_test) {
                    if modules.iter().any(in_package) {
                        list.push(record.clone());
                    }
                }
                continue;
            }
        }
        for list in &mut per_test {
            list.push(record.clone());
        }
    }
    per_test
}

fn group_units(records: &[TraceRecord]) -> BTreeMap<(u32, u32), Vec<&TraceRecord>> {
    let mut units: BTreeMap<(u32, u32), Vec<&TraceRecord>> = BTreeMap::new();
    for record in records {
        units
            .entry((record.pid, record.tid))
            .or_default()
            .push(record);
    }
    units
}

fn started_test(record: &TraceRecord, roots: &[PathBuf], tests: &[String]) -> Option<usize> {
    if record.kind != TraceKind::Test {
        return None;
    }
    let paths = repository_paths(roots, &record.path);
    tests.iter().position(|test| paths.contains(test))
}

/// How a batched run started one test file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestRun {
    /// A process or worker thread wrote a `test` record of the file.
    pub started: bool,
    /// The unit that ran the file also ran another listed test file. The
    /// files share one module cache, so a module that the first file loaded is
    /// missing from the records of the later files.
    pub shares_unit: bool,
}

/// Reports for each entry of `tests` how the run started it, in the order of
/// `tests`.
pub fn test_runs(records: &[TraceRecord], roots: &[PathBuf], tests: &[String]) -> Vec<TestRun> {
    let mut runs = vec![
        TestRun {
            started: false,
            shares_unit: false,
        };
        tests.len()
    ];
    for unit in group_units(records).values() {
        let mut ran: Vec<usize> = unit
            .iter()
            .filter_map(|record| started_test(record, roots, tests))
            .collect();
        ran.sort_unstable();
        ran.dedup();
        for &index in &ran {
            runs[index].started = true;
            runs[index].shares_unit |= ran.len() > 1;
        }
    }
    runs
}

fn module_paths<'a>(
    records: impl Iterator<Item = &'a TraceRecord>,
    roots: &[PathBuf],
) -> HashSet<String> {
    records
        .filter(|record| record.kind == TraceKind::Module)
        .flat_map(|record| root_relative_paths(roots, &record.path))
        .collect()
}

fn dependency_dir(manifest: &str) -> Option<String> {
    let path = Path::new(manifest);
    if path.file_name()? != "package.json" || !manifest.contains("node_modules/") {
        return None;
    }
    let dir = path.parent()?.to_str()?;
    Some(format!("{dir}/"))
}

/// The `data` of the JSON envelope of a batched audit: one report for each test
/// file, in the order of the `--test` options.
#[derive(Debug, Serialize)]
pub struct AuditBatchData {
    /// The reports, one for each test file.
    pub reports: Vec<AuditReport>,
}
