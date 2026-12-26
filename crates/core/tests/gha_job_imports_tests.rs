use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use soll_core::gha::jobs_with_affected_imports;

fn jobs(count: usize, uses: &[&str]) -> HashMap<String, Vec<String>> {
    (0..count)
        .map(|job| {
            (
                format!("j{job}"),
                uses.iter().map(ToString::to_string).collect(),
            )
        })
        .collect()
}

fn runs(folders: &[&str]) -> HashSet<String> {
    folders.iter().map(ToString::to_string).collect()
}

fn manifest(path: &str) -> Option<String> {
    (path == "app/package.json").then(|| "{\"main\":\"i.js\"}".to_string())
}

fn sorted(found: HashSet<String>) -> Vec<String> {
    let mut found: Vec<String> = found.into_iter().collect();
    found.sort();
    found
}

#[test]
fn a_manifest_is_read_once_per_job_and_not_once_per_edge() {
    let job_uses = jobs(100, &["app"]);
    let node_runs = runs(&["app"]);
    for edges in [10, 1000, 3000] {
        let paths: Vec<String> = (0..edges).map(|index| format!("s/f{index}.sh")).collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let reads = Cell::new(0);
        let found = jobs_with_affected_imports(&paths, &job_uses, &node_runs, |path| {
            reads.set(reads.get() + 1);
            manifest(path)
        });
        assert!(found.is_empty(), "{edges} edges");
        assert_eq!(reads.get(), 100, "{edges} edges");
    }
}

#[test]
fn a_job_with_two_folders_reads_two_manifests() {
    let job_uses = jobs(1, &["app", "lib"]);
    let node_runs = runs(&["app", "lib"]);
    let reads = Cell::new(0);
    jobs_with_affected_imports(&["s/f.sh"], &job_uses, &node_runs, |path| {
        reads.set(reads.get() + 1);
        manifest(path)
    });
    assert_eq!(reads.get(), 2);
}

#[test]
fn no_affected_import_reads_no_manifest() {
    let job_uses = jobs(100, &["app"]);
    let reads = Cell::new(0);
    let found = jobs_with_affected_imports(&[], &job_uses, &runs(&["app"]), |path| {
        reads.set(reads.get() + 1);
        manifest(path)
    });
    assert!(found.is_empty());
    assert_eq!(reads.get(), 0);
}

#[test]
fn a_job_that_runs_no_node_folder_reads_no_manifest() {
    let job_uses = jobs(100, &["app"]);
    let reads = Cell::new(0);
    let found = jobs_with_affected_imports(&["app/i.js"], &job_uses, &runs(&[]), |path| {
        reads.set(reads.get() + 1);
        manifest(path)
    });
    assert!(found.is_empty());
    assert_eq!(reads.get(), 0);
}

#[test]
fn the_selection_rules_stay_as_on_main() {
    let mut job_uses = jobs(0, &[]);
    job_uses.insert("literal".into(), vec!["scripts/a.sh".into()]);
    job_uses.insert("node".into(), vec!["app".into()]);
    job_uses.insert("other".into(), vec!["lib".into()]);
    let node_runs = runs(&["app"]);
    let select = |path: &str| {
        sorted(jobs_with_affected_imports(
            &[path],
            &job_uses,
            &node_runs,
            manifest,
        ))
    };
    assert_eq!(select("scripts/a.sh"), vec!["literal"]);
    assert_eq!(select("app/i.js"), vec!["node"]);
    assert_eq!(select("app/deep/x.js"), vec!["node"]);
    assert!(select("app2/i.js").is_empty());
    assert!(select("lib/x.js").is_empty());
    assert_eq!(select("lib"), vec!["other"]);
}

#[test]
fn the_dot_folder_matches_by_its_main_file_and_the_empty_folder_by_prefix() {
    let job_uses = jobs(1, &["."]);
    let node_runs = runs(&["."]);
    let found = jobs_with_affected_imports(&["src/x.js"], &job_uses, &node_runs, |_| None);
    assert!(found.is_empty());
    let root_manifest =
        |path: &str| (path == "package.json").then(|| "{\"main\":\"i.js\"}".to_string());
    let found = jobs_with_affected_imports(&["i.js"], &job_uses, &node_runs, root_manifest);
    assert_eq!(sorted(found), vec!["j0"]);
    let job_uses = jobs(1, &[""]);
    let node_runs = runs(&[""]);
    let found = jobs_with_affected_imports(&["src/x.js"], &job_uses, &node_runs, |_| None);
    assert_eq!(sorted(found), vec!["j0"]);
}

fn reference(paths: &[&str], uses: &[&str], node_runs: &HashSet<String>) -> bool {
    paths.iter().any(|path| {
        uses.iter().any(|entry| {
            entry == path
                || (node_runs.contains(*entry)
                    && path
                        .strip_prefix(entry)
                        .is_some_and(|rest| entry.is_empty() || rest.starts_with('/')))
        })
    })
}

#[test]
fn a_folder_matches_a_path_as_the_scan_of_main_does() {
    let folders = ["", "app", "a", "a/b", "a/b/c", "x.js"];
    let paths = [
        "app",
        "app/i.js",
        "app2/i.js",
        "a/b",
        "a/b/c",
        "a/b/c/d",
        "a/bc",
        "a//b",
        "a/b/",
        "x.js",
        "x.js/y",
        "",
        "/a",
        "other",
    ];
    for folder in folders {
        for path in paths {
            let uses = [folder];
            let node_runs = runs(&[folder]);
            let expected = reference(&[path], &uses, &node_runs);
            let job_uses = jobs(1, &uses);
            let found = jobs_with_affected_imports(&[path], &job_uses, &node_runs, |_| None);
            assert_eq!(
                !found.is_empty(),
                expected,
                "folder {folder:?} path {path:?}"
            );
        }
    }
}
