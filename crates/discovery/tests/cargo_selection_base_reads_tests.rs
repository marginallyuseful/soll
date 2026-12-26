use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use soll_core::MemoryFs;
use soll_discovery::cargo_selection::cargo_findings;

const LOCK_BASE: &str = "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"b\"\nversion = \"0.1.0\"\ndependencies = [\"a\"]\n\n[[package]]\nname = \"c\"\nversion = \"0.1.0\"\n";

fn package(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

#[test]
fn a_changed_manifest_and_lock_are_read_from_the_base_once_each() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/project/Cargo.toml",
        "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"2\"\n",
    );
    fs.add_file(
        "/project/Cargo.lock",
        &LOCK_BASE.replace("\"c\"\nversion = \"0.1.0\"", "\"c\"\nversion = \"0.2.0\""),
    );
    fs.add_file(
        "/project/a/Cargo.toml",
        &package("a", "[features]\nx = []\n"),
    );
    fs.add_file("/project/a/src/lib.rs", "pub fn a() {}\n");
    fs.add_file(
        "/project/b/Cargo.toml",
        &package("b", "[dependencies]\na = { path = \"../a\" }\n"),
    );
    fs.add_file("/project/b/src/lib.rs", "pub fn b() {}\n");
    fs.add_file("/project/c/Cargo.toml", &package("c", ""));
    fs.add_file("/project/c/src/lib.rs", "pub fn c() {}\n");
    let reads: RefCell<BTreeMap<PathBuf, usize>> = RefCell::default();
    let read_base = |path: &Path| {
        *reads.borrow_mut().entry(path.to_path_buf()).or_default() += 1;
        if path.ends_with("Cargo.lock") {
            Some(LOCK_BASE.to_string())
        } else {
            Some(package("a", ""))
        }
    };
    let changed = [PathBuf::from("Cargo.lock"), PathBuf::from("a/Cargo.toml")];
    let findings = cargo_findings(Path::new("/project"), &fs, &changed, &read_base);
    assert!(!findings.is_empty());
    let counts = reads.borrow();
    assert!(
        counts.values().all(|count| *count == 1) && counts.len() == 2,
        "base reads: {counts:?}"
    );
}
