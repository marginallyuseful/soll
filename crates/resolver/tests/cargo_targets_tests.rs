//! Tests for Cargo target discovery from a manifest and directory listings.

use std::path::{Path, PathBuf};

use soll_core::MemoryFs;
use soll_resolver::cargo_targets::{cargo_targets, package_dir_of, CargoTarget, TargetKind};

const PKG: &str = "[package]\nname = \"my-pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

fn fs(manifest: &str, files: &[&str]) -> MemoryFs {
    let mut vfs = MemoryFs::new();
    vfs.add_file("/p/Cargo.toml", manifest);
    for file in files {
        vfs.add_file(&format!("/p/{file}"), "");
    }
    vfs
}

fn targets(vfs: &MemoryFs) -> Vec<(TargetKind, String, String)> {
    cargo_targets(Path::new("/p"), vfs)
        .into_iter()
        .map(|t: CargoTarget| {
            let root = t
                .root
                .strip_prefix("/p")
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (t.kind, t.name, root)
        })
        .collect()
}

fn t(kind: TargetKind, name: &str, root: &str) -> (TargetKind, String, String) {
    (kind, name.to_owned(), root.to_owned())
}

#[test]
fn auto_discovery_finds_every_conventional_target() {
    let vfs = fs(
        PKG,
        &[
            "src/lib.rs",
            "src/main.rs",
            "src/bin/a.rs",
            "src/bin/b/main.rs",
            "src/bin/b/other.rs",
            "tests/one.rs",
            "tests/two/main.rs",
            "tests/two/helper.rs",
            "tests/common/mod.rs",
            "benches/speed.rs",
            "examples/demo.rs",
            "build.rs",
        ],
    );
    assert_eq!(
        targets(&vfs),
        vec![
            t(TargetKind::Lib, "my_pkg", "src/lib.rs"),
            t(TargetKind::Bin, "a", "src/bin/a.rs"),
            t(TargetKind::Bin, "b", "src/bin/b/main.rs"),
            t(TargetKind::Bin, "my-pkg", "src/main.rs"),
            t(TargetKind::Test, "one", "tests/one.rs"),
            t(TargetKind::Test, "two", "tests/two/main.rs"),
            t(TargetKind::Bench, "speed", "benches/speed.rs"),
            t(TargetKind::Example, "demo", "examples/demo.rs"),
            t(TargetKind::BuildScript, "build-script-build", "build.rs"),
        ]
    );
}

#[test]
fn declared_test_with_path_is_added_to_discovered_tests() {
    let manifest = format!("{PKG}\n[[test]]\nname = \"x\"\npath = \"it/x.rs\"\n");
    let vfs = fs(&manifest, &["it/x.rs", "tests/one.rs"]);
    assert_eq!(
        targets(&vfs),
        vec![
            t(TargetKind::Test, "one", "tests/one.rs"),
            t(TargetKind::Test, "x", "it/x.rs"),
        ]
    );
}

#[test]
fn declared_test_replaces_the_discovered_one_with_the_same_path() {
    let manifest = format!("{PKG}\n[[test]]\nname = \"renamed\"\npath = \"tests/one.rs\"\n");
    let vfs = fs(&manifest, &["tests/one.rs"]);
    assert_eq!(
        targets(&vfs),
        vec![t(TargetKind::Test, "renamed", "tests/one.rs")]
    );
}

#[test]
fn declared_test_without_path_uses_the_discovered_file() {
    let manifest = format!("{PKG}\n[[test]]\nname = \"one\"\nrequired-features = [\"f\"]\n");
    let vfs = fs(&manifest, &["tests/one/main.rs"]);
    assert_eq!(
        targets(&vfs),
        vec![t(TargetKind::Test, "one", "tests/one/main.rs")]
    );
}

#[test]
fn auto_flags_set_to_false_disable_discovery() {
    let manifest = format!(
        "{PKG}autobins = false\nautotests = false\nautoexamples = false\nautobenches = false\nautolib = false\nbuild = false\n"
    );
    let vfs = fs(
        &manifest,
        &[
            "src/lib.rs",
            "src/main.rs",
            "src/bin/a.rs",
            "tests/one.rs",
            "benches/b.rs",
            "examples/e.rs",
            "build.rs",
        ],
    );
    assert_eq!(targets(&vfs), Vec::new());
}

#[test]
fn auto_flag_false_still_keeps_declared_targets() {
    let manifest =
        format!("{PKG}autotests = false\n\n[[test]]\nname = \"x\"\npath = \"it/x.rs\"\n");
    let vfs = fs(&manifest, &["it/x.rs", "tests/one.rs"]);
    assert_eq!(targets(&vfs), vec![t(TargetKind::Test, "x", "it/x.rs")]);
}

#[test]
fn lib_section_sets_name_and_path() {
    let manifest = format!("{PKG}\n[lib]\nname = \"core_api\"\npath = \"lib/api.rs\"\n");
    let vfs = fs(&manifest, &["lib/api.rs"]);
    assert_eq!(
        targets(&vfs),
        vec![t(TargetKind::Lib, "core_api", "lib/api.rs")]
    );
}

#[test]
fn declared_bin_with_path_and_discovered_bins_coexist() {
    let manifest = format!("{PKG}\n[[bin]]\nname = \"tool\"\npath = \"cli/tool.rs\"\n");
    let vfs = fs(&manifest, &["cli/tool.rs", "src/bin/other.rs"]);
    assert_eq!(
        targets(&vfs),
        vec![
            t(TargetKind::Bin, "other", "src/bin/other.rs"),
            t(TargetKind::Bin, "tool", "cli/tool.rs"),
        ]
    );
}

#[test]
fn edition_2015_with_declared_bin_disables_discovery_of_other_bins() {
    let manifest = "[package]\nname = \"old\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"tool\"\npath = \"cli/tool.rs\"\n";
    let vfs = fs(manifest, &["cli/tool.rs", "src/bin/other.rs"]);
    assert_eq!(
        targets(&vfs),
        vec![t(TargetKind::Bin, "tool", "cli/tool.rs")]
    );
}

#[test]
fn workspace_inherited_edition_2015_is_read_from_the_workspace_manifest() {
    let mut vfs = MemoryFs::new();
    vfs.add_file(
        "/p/Cargo.toml",
        "[workspace]\nmembers = [\"m\"]\n[workspace.package]\nedition = \"2015\"\n",
    );
    vfs.add_file(
        "/p/m/Cargo.toml",
        "[package]\nname = \"m\"\nversion = \"0.1.0\"\nedition.workspace = true\n\n[[bin]]\nname = \"tool\"\npath = \"cli/tool.rs\"\n",
    );
    vfs.add_file("/p/m/cli/tool.rs", "");
    vfs.add_file("/p/m/src/bin/other.rs", "");
    let got = cargo_targets(Path::new("/p/m"), &vfs);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].name, "tool");
}

#[test]
fn build_script_path_is_read_from_the_package_table() {
    let manifest = PKG.to_owned() + "build = \"tools/build.rs\"\n";
    let vfs = fs(&manifest, &["tools/build.rs"]);
    assert_eq!(
        targets(&vfs),
        vec![t(
            TargetKind::BuildScript,
            "build-script-build",
            "tools/build.rs"
        )]
    );
}

#[test]
fn virtual_manifest_has_no_targets() {
    let vfs = fs("[workspace]\nmembers = []\n", &["src/lib.rs"]);
    assert_eq!(targets(&vfs), Vec::new());
}

#[test]
fn package_dir_of_finds_the_nearest_package_manifest() {
    let mut vfs = MemoryFs::new();
    vfs.add_file("/ws/Cargo.toml", "[workspace]\nmembers = [\"c\"]\n");
    vfs.add_file("/ws/c/Cargo.toml", PKG);
    vfs.add_file("/ws/c/tests/a.rs", "");
    assert_eq!(
        package_dir_of(Path::new("/ws/c/tests/a.rs"), Path::new("/ws"), &vfs),
        Some(PathBuf::from("/ws/c"))
    );
    assert_eq!(
        package_dir_of(Path::new("/ws/other/a.rs"), Path::new("/ws"), &vfs),
        None
    );
}
