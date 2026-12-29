use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use soll_core::{MemoryFs, Vfs};
use soll_discovery::cargo_selection::cargo_findings;

const MEMBERS: usize = 30;
const DEPENDENCIES: usize = 30;
const CHANGED: usize = 10;

struct Counting {
    inner: MemoryFs,
    reads: Mutex<BTreeMap<PathBuf, usize>>,
}

impl Counting {
    fn count(&self, path: &Path) {
        if path.ends_with("Cargo.toml") {
            *self
                .reads
                .lock()
                .unwrap()
                .entry(path.to_path_buf())
                .or_default() += 1;
        }
    }
}

impl Vfs for Counting {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.count(path);
        self.inner.read_to_string(path)
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.count(path);
        self.inner.read(path)
    }
    fn is_file(&self, path: &Path) -> bool {
        self.inner.is_file(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }
    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.inner.read_dir(dir)
    }
    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.inner.file_size(path)
    }
}

fn root_manifest(requirement: &str) -> String {
    let mut text = String::from("[workspace]\nmembers = [");
    text.push_str(
        &(0..MEMBERS)
            .map(|i| format!("\"m{i}\""))
            .collect::<Vec<_>>()
            .join(", "),
    );
    text.push_str("]\nresolver = \"2\"\n[workspace.dependencies]\n");
    for i in 0..DEPENDENCIES {
        if i < CHANGED {
            text.push_str(&format!("d{i}x = {requirement}\n"));
        } else {
            text.push_str(&format!("d{i}x = \"1\"\n"));
        }
    }
    text
}

fn member_manifest(index: usize) -> String {
    let mut text = format!(
        "[package]\nname = \"m{index}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\n"
    );
    for i in 0..DEPENDENCIES {
        text.push_str(&format!("d{i}x = {{ workspace = true }}\n"));
    }
    text
}

fn lock() -> String {
    let mut text = String::from("version = 4\n");
    let deps: Vec<String> = (0..DEPENDENCIES).map(|i| format!("\"d{i}x\"")).collect();
    for i in 0..MEMBERS {
        text.push_str(&format!(
            "\n[[package]]\nname = \"m{i}\"\nversion = \"0.1.0\"\ndependencies = [{}]\n",
            deps.join(", ")
        ));
    }
    for i in 0..DEPENDENCIES {
        text.push_str(&format!(
            "\n[[package]]\nname = \"d{i}x\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"c{i}\"\n"
        ));
    }
    text
}

#[test]
fn each_manifest_is_read_once_per_side_when_many_workspace_entries_change() {
    let mut inner = MemoryFs::new();
    inner.add_file(
        "/project/Cargo.toml",
        &root_manifest("{ version = \"1\", features = [\"f\"] }"),
    );
    inner.add_file("/project/Cargo.lock", &lock());
    for i in 0..MEMBERS {
        inner.add_file(&format!("/project/m{i}/Cargo.toml"), &member_manifest(i));
        inner.add_file(&format!("/project/m{i}/src/lib.rs"), "pub fn f() {}\n");
    }
    let fs = Counting {
        inner,
        reads: Mutex::default(),
    };
    let base_reads: Mutex<BTreeMap<PathBuf, usize>> = Mutex::default();
    let base_root = root_manifest("\"1\"");
    let read_base = |path: &Path| {
        *base_reads
            .lock()
            .unwrap()
            .entry(path.to_path_buf())
            .or_default() += 1;
        if path.ends_with("Cargo.lock") {
            Some(lock())
        } else {
            Some(base_root.clone())
        }
    };
    let changed = [PathBuf::from("Cargo.toml"), PathBuf::from("Cargo.lock")];
    let findings = cargo_findings(Path::new("/project"), &fs, &changed, &read_base);
    assert!(!findings.is_empty());
    let head = fs.reads.lock().unwrap();
    assert_eq!(head.len(), MEMBERS + 1, "head reads: {head:?}");
    assert!(
        head.values().all(|count| *count == 1),
        "head reads: {head:?}"
    );
    let base = base_reads.lock().unwrap();
    assert!(
        base.values().all(|count| *count == 1),
        "base reads: {base:?}"
    );
}
