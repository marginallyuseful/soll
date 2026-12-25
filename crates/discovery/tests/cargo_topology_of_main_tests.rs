use std::path::Path;

use soll_core::workspace::{WorkspaceDiscovery, WorkspacePackage};
use soll_core::MemoryFs;
use soll_discovery::cargo::cargo_member_packages;
use soll_discovery::cargo_legacy::legacy_cargo_packages;
use soll_discovery::CargoWorkspaceDiscovery;

fn package(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn workspace(members: &[&str], extra: &str, root_package: Option<String>) -> String {
    let list: Vec<String> = members
        .iter()
        .map(|member| format!("\"{member}\""))
        .collect();
    format!(
        "{}[workspace]\nmembers = [{}]\n{extra}",
        root_package.unwrap_or_default(),
        list.join(", ")
    )
}

fn layout(manifests: &[(&str, String)]) -> MemoryFs {
    let mut fs = MemoryFs::new();
    for (dir, manifest) in manifests {
        fs.add_file(
            &format!("/ws/{dir}/Cargo.toml").replace("//", "/"),
            manifest,
        );
    }
    fs
}

fn path_dependency(name: &str, path: &str) -> String {
    format!("[dependencies]\n{name} = {{ path = \"{path}\" }}\n")
}

fn layouts() -> Vec<(&'static str, MemoryFs)> {
    vec![
        ("no manifest", layout(&[("crates/a", package("a", ""))])),
        ("single package", layout(&[("", package("root", ""))])),
        (
            "virtual workspace",
            layout(&[
                ("", workspace(&["crates/a", "crates/b"], "", None)),
                ("crates/a", package("a", "")),
                ("crates/b", package("b", "")),
            ]),
        ),
        (
            "root package and workspace",
            layout(&[
                ("", workspace(&["crates/a"], "", Some(package("root", "")))),
                ("crates/a", package("a", "")),
            ]),
        ),
        (
            "root package named in members",
            layout(&[
                (
                    "",
                    workspace(&[".", "crates/a"], "", Some(package("root", ""))),
                ),
                ("crates/a", package("a", "")),
            ]),
        ),
        (
            "single level glob",
            layout(&[
                ("", workspace(&["crates/*"], "", None)),
                ("crates/a", package("a", "")),
                ("crates/b", package("b", "")),
            ]),
        ),
        (
            "double star glob",
            layout(&[
                ("", workspace(&["crates/**"], "", None)),
                ("crates/g/h", package("deep", "")),
                ("crates/a", package("a", "")),
            ]),
        ),
        (
            "glob below an excluded path",
            layout(&[
                (
                    "",
                    workspace(&["crates/*"], "exclude = [\"crates/x\"]\n", None),
                ),
                ("crates/a", package("a", "")),
                ("crates/x", package("x", "")),
            ]),
        ),
        (
            "path dependency below the root outside the members",
            layout(&[
                ("", workspace(&["crates/a"], "", None)),
                (
                    "crates/a",
                    package("a", &path_dependency("util", "../../vend/util")),
                ),
                ("vend/util", package("util", "")),
            ]),
        ),
        (
            "member outside the root",
            layout(&[("", workspace(&["../x"], "", Some(package("root", ""))))]),
        ),
        (
            "package without a workspace and a path dependency",
            layout(&[
                ("", package("root", &path_dependency("util", "util"))),
                ("util", package("util", "")),
            ]),
        ),
        (
            "nested workspace below the root",
            layout(&[
                ("", workspace(&["crates/a"], "", Some(package("root", "")))),
                ("crates/a", package("a", "")),
                ("sub", workspace(&["p"], "", None)),
                ("sub/p", package("p", "")),
            ]),
        ),
        (
            "unparsable manifest",
            layout(&[("", "[package\nname = ".to_string())]),
        ),
    ]
}

fn sorted(mut packages: Vec<WorkspacePackage>) -> Vec<WorkspacePackage> {
    packages.sort_by(|left, right| left.name.cmp(&right.name));
    packages
}

fn main_packages(fs: &MemoryFs) -> Vec<WorkspacePackage> {
    sorted(legacy_cargo_packages(Path::new("/ws"), fs))
}

#[test]
fn the_shared_topology_has_the_cargo_packages_of_main_in_every_layout() {
    for (name, fs) in layouts() {
        let topology = CargoWorkspaceDiscovery
            .discover(Path::new("/ws"), &fs)
            .expect("a topology");
        assert_eq!(
            sorted(topology.packages().to_vec()),
            main_packages(&fs),
            "layout: {name}"
        );
    }
}

#[test]
fn the_list_of_the_rust_reducer_has_the_extra_packages_of_the_new_rule() {
    let names = |fs: &MemoryFs| -> Vec<String> {
        sorted(cargo_member_packages(Path::new("/ws"), fs))
            .iter()
            .map(|package| package.name.clone())
            .collect()
    };
    let layouts = layouts();
    let find = |label: &str| &layouts.iter().find(|(name, _)| *name == label).unwrap().1;

    assert_eq!(names(find("root package and workspace")), ["a", "root"]);
    assert_eq!(
        names(find("path dependency below the root outside the members")),
        ["a", "util"]
    );
    assert_eq!(names(find("double star glob")), ["a", "deep"]);
}
