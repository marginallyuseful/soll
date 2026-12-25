use std::path::Path;

use soll_core::workspace::{WorkspaceDiscovery, WorkspacePackage};
use soll_core::MemoryFs;
use soll_discovery::cargo::cargo_member_packages;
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

struct Case {
    label: &'static str,
    fs: MemoryFs,
    topology: &'static [(&'static str, &'static str)],
    topology_in_order: bool,
}

fn case(
    label: &'static str,
    fs: MemoryFs,
    topology: &'static [(&'static str, &'static str)],
    topology_in_order: bool,
) -> Case {
    Case {
        label,
        fs,
        topology,
        topology_in_order,
    }
}

fn cases() -> Vec<Case> {
    vec![
        case(
            "no manifest",
            layout(&[("crates/a", package("a", ""))]),
            &[],
            true,
        ),
        case(
            "single package",
            layout(&[("", package("root", ""))]),
            &[("root", ".")],
            true,
        ),
        case(
            "virtual workspace",
            layout(&[
                ("", workspace(&["crates/a", "crates/b"], "", None)),
                ("crates/a", package("a", "")),
                ("crates/b", package("b", "")),
            ]),
            &[("a", "crates/a"), ("b", "crates/b")],
            true,
        ),
        case(
            "root package and workspace",
            layout(&[
                ("", workspace(&["crates/a"], "", Some(package("root", "")))),
                ("crates/a", package("a", "")),
            ]),
            &[("a", "crates/a")],
            true,
        ),
        case(
            "root package named in members",
            layout(&[
                (
                    "",
                    workspace(&[".", "crates/a"], "", Some(package("root", ""))),
                ),
                ("crates/a", package("a", "")),
            ]),
            &[("root", "."), ("a", "crates/a")],
            true,
        ),
        case(
            "single level glob",
            layout(&[
                ("", workspace(&["crates/*"], "", None)),
                ("crates/a", package("a", "")),
                ("crates/b", package("b", "")),
            ]),
            &[("a", "crates/a"), ("b", "crates/b")],
            false,
        ),
        case(
            "double star glob",
            layout(&[
                ("", workspace(&["crates/**"], "", None)),
                ("crates/g/h", package("deep", "")),
                ("crates/a", package("a", "")),
            ]),
            &[("a", "crates/a")],
            true,
        ),
        case(
            "glob below an excluded path",
            layout(&[
                (
                    "",
                    workspace(&["crates/*"], "exclude = [\"crates/x\"]\n", None),
                ),
                ("crates/a", package("a", "")),
                ("crates/x", package("x", "")),
            ]),
            &[("a", "crates/a"), ("x", "crates/x")],
            false,
        ),
        case(
            "path dependency below the root outside the members",
            layout(&[
                ("", workspace(&["crates/a"], "", None)),
                (
                    "crates/a",
                    package("a", &path_dependency("util", "../../vend/util")),
                ),
                ("vend/util", package("util", "")),
            ]),
            &[("a", "crates/a")],
            true,
        ),
        case(
            "member outside the root",
            layout(&[("", workspace(&["../x"], "", Some(package("root", ""))))]),
            &[],
            true,
        ),
        case(
            "package without a workspace and a path dependency",
            layout(&[
                ("", package("root", &path_dependency("util", "util"))),
                ("util", package("util", "")),
            ]),
            &[("root", ".")],
            true,
        ),
        case(
            "nested workspace below the root",
            layout(&[
                ("", workspace(&["crates/a"], "", Some(package("root", "")))),
                ("crates/a", package("a", "")),
                ("sub", workspace(&["p"], "", None)),
                ("sub/p", package("p", "")),
            ]),
            &[("a", "crates/a")],
            true,
        ),
        case(
            "unparsable manifest",
            layout(&[("", "[package\nname = ".to_string())]),
            &[],
            true,
        ),
    ]
}

fn pairs(packages: &[WorkspacePackage]) -> Vec<(String, String)> {
    packages
        .iter()
        .map(|package| {
            (
                package.name.clone(),
                package.path.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

fn expected(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(name, path)| (name.to_string(), path.to_string()))
        .collect()
}

fn assert_packages(
    label: &str,
    packages: &[WorkspacePackage],
    list: &[(&str, &str)],
    in_order: bool,
) {
    let mut actual = pairs(packages);
    let mut wanted = expected(list);
    if !in_order {
        actual.sort();
        wanted.sort();
    }
    assert_eq!(actual, wanted, "layout: {label}");
}

#[test]
fn the_shared_topology_has_the_cargo_packages_of_main_in_every_layout() {
    for case in cases() {
        let topology = CargoWorkspaceDiscovery
            .discover(Path::new("/ws"), &case.fs)
            .expect("a topology");
        assert_packages(
            case.label,
            topology.packages(),
            case.topology,
            case.topology_in_order,
        );
    }
}

#[test]
fn the_list_of_the_rust_reducer_has_the_extra_packages_of_the_new_rule() {
    let cases = cases();
    let reducer_packages = |label: &str| {
        let case = cases.iter().find(|case| case.label == label).unwrap();
        cargo_member_packages(Path::new("/ws"), &case.fs)
    };

    assert_packages(
        "root package and workspace",
        &reducer_packages("root package and workspace"),
        &[("root", "."), ("a", "crates/a")],
        true,
    );
    assert_packages(
        "path dependency below the root outside the members",
        &reducer_packages("path dependency below the root outside the members"),
        &[("a", "crates/a"), ("util", "vend/util")],
        true,
    );
    assert_packages(
        "double star glob",
        &reducer_packages("double star glob"),
        &[("a", "crates/a"), ("deep", "crates/g/h")],
        false,
    );
}
