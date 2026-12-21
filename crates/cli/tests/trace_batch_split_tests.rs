use std::path::PathBuf;

use soll_cli::trace_audit::{TraceKind, TraceRecord};
use soll_cli::trace_batch::split_by_test;

const ROOT: &str = "/repo";

fn record(pid: u32, tid: u32, kind: TraceKind, path: &str) -> TraceRecord {
    TraceRecord {
        pid,
        tid,
        kind,
        path: format!("{ROOT}/{path}"),
    }
}

fn paths(records: &[TraceRecord]) -> Vec<String> {
    let mut paths: Vec<String> = records
        .iter()
        .filter(|record| record.kind == TraceKind::Read)
        .map(|record| record.path.trim_start_matches("/repo/").to_owned())
        .collect();
    paths.sort();
    paths
}

fn split(records: Vec<TraceRecord>) -> Vec<Vec<String>> {
    let tests = vec!["a.test.ts".to_owned(), "b.test.ts".to_owned()];
    split_by_test(&records, &[PathBuf::from(ROOT)], &tests)
        .iter()
        .map(|list| paths(list))
        .collect()
}

fn worker(pid: u32, test: &str, package: &str) -> Vec<TraceRecord> {
    vec![
        record(pid, 0, TraceKind::Test, test),
        record(
            pid,
            0,
            TraceKind::Module,
            &format!("node_modules/{package}/index.js"),
        ),
    ]
}

#[test]
fn a_dependency_manifest_read_by_the_runner_goes_to_the_test_files_that_loaded_the_package() {
    let mut records = vec![
        record(1, 0, TraceKind::Read, "node_modules/zod/package.json"),
        record(1, 0, TraceKind::Read, "node_modules/jsdom/package.json"),
    ];
    records.extend(worker(2, "a.test.ts", "zod"));
    records.extend(worker(3, "b.test.ts", "jsdom"));
    let lists = split(records);
    assert_eq!(lists[0], vec!["node_modules/zod/package.json"]);
    assert_eq!(lists[1], vec!["node_modules/jsdom/package.json"]);
}

#[test]
fn a_manifest_of_a_package_that_no_test_file_loaded_stays_shared() {
    let mut records = vec![record(
        1,
        0,
        TraceKind::Read,
        "node_modules/jsdom/package.json",
    )];
    records.extend(worker(2, "a.test.ts", "zod"));
    records.extend(worker(3, "b.test.ts", "zod"));
    let lists = split(records);
    assert_eq!(lists[0], vec!["node_modules/jsdom/package.json"]);
    assert_eq!(lists[1], vec!["node_modules/jsdom/package.json"]);
}

#[test]
fn a_manifest_of_a_package_that_the_runner_loaded_stays_shared() {
    let mut records = vec![
        record(1, 0, TraceKind::Module, "node_modules/vitest/index.js"),
        record(1, 0, TraceKind::Read, "node_modules/vitest/package.json"),
    ];
    records.extend(worker(2, "a.test.ts", "vitest"));
    records.extend(worker(3, "b.test.ts", "zod"));
    let lists = split(records);
    assert_eq!(lists[0], vec!["node_modules/vitest/package.json"]);
    assert_eq!(lists[1], vec!["node_modules/vitest/package.json"]);
}

#[test]
fn a_workspace_manifest_stays_shared() {
    let mut records = vec![record(1, 0, TraceKind::Read, "package.json")];
    records.extend(worker(2, "a.test.ts", "zod"));
    records.extend(worker(3, "b.test.ts", "jsdom"));
    let lists = split(records);
    assert_eq!(lists[0], vec!["package.json"]);
    assert_eq!(lists[1], vec!["package.json"]);
}
