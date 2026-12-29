use std::path::Path;

use soll_core::MemoryFs;
use soll_discovery::cargo_dependents::cargo_dependents;

fn package(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

#[test]
fn a_package_outside_the_scanned_workspaces_has_unknown_dependents() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/project/Cargo.toml",
        "[workspace]\nmembers = [\"a\"]\nexclude = [\"loose\"]\nresolver = \"2\"\n",
    );
    fs.add_file("/project/a/Cargo.toml", &package("a", ""));
    fs.add_file("/project/loose/Cargo.toml", &package("loose", ""));
    let root = Path::new("/project");
    let member = cargo_dependents(root, &fs, Path::new("/project/a"));
    assert!(member.is_some_and(|found| found.dependents.is_empty()));
    let loose = cargo_dependents(root, &fs, Path::new("/project/loose"));
    assert!(
        loose.is_none(),
        "dependents of a package outside the scan: {loose:?}"
    );
}

#[test]
fn a_package_folder_without_a_manifest_has_no_dependents() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/project/Cargo.toml",
        "[workspace]\nmembers = [\"a\"]\nresolver = \"2\"\n",
    );
    fs.add_file("/project/a/Cargo.toml", &package("a", ""));
    let found = cargo_dependents(Path::new("/project"), &fs, Path::new("/project/gone"));
    assert!(found.is_some_and(|found| found.dependents.is_empty()));
}
