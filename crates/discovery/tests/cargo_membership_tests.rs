use soll_core::MemoryFs;
use soll_discovery::cargo::cargo_member_dirs;
use std::path::{Path, PathBuf};

fn package(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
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

fn members(fs: &MemoryFs) -> Vec<String> {
    cargo_member_dirs(Path::new("/ws"), fs)
        .expect("a manifest at the root")
        .iter()
        .map(|dir| {
            dir.strip_prefix("/ws")
                .map(|rel| rel.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect()
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|item| item.to_string()).collect()
}

#[test]
fn a_manifest_without_a_workspace_table_has_only_the_root_package() {
    let fs = layout(&[
        ("", package("root", "")),
        (
            "ex/demo",
            package("demo", "[dependencies]\nroot = { path = \"../..\" }\n"),
        ),
    ]);

    assert_eq!(members(&fs), strings(&[""]));
}

#[test]
fn an_excluded_path_is_not_a_member_and_the_root_package_is() {
    let fs = layout(&[
        (
            "",
            package("root", "\n[workspace]\nexclude = [\"tools/t\"]\n"),
        ),
        ("tools/t", package("t", "")),
    ]);

    assert_eq!(members(&fs), strings(&[""]));
}

#[test]
fn a_glob_member_list_skips_an_excluded_path_and_a_nested_package() {
    let fs = layout(&[
        (
            "",
            "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/skip\"]\n".to_string(),
        ),
        ("crates/a", package("a", "")),
        ("crates/skip", package("skip", "")),
        ("crates/b", package("b", "")),
        ("crates/a/fuzz", package("fuzz", "\n[workspace]\n")),
    ]);

    assert_eq!(members(&fs), strings(&["crates/a", "crates/b"]));
}

#[test]
fn an_exclude_entry_is_a_literal_path_and_not_a_glob() {
    let fs = layout(&[
        (
            "",
            "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/skip*\"]\n".to_string(),
        ),
        ("crates/a", package("a", "")),
        ("crates/skipme", package("skipme", "")),
    ]);

    assert_eq!(members(&fs), strings(&["crates/a", "crates/skipme"]));
}

#[test]
fn a_glob_can_span_more_than_one_path_component() {
    let fs = layout(&[
        ("", "[workspace]\nmembers = [\"a/*/c\"]\n".to_string()),
        ("a/x/c", package("c1", "")),
        ("a/y/c", package("c2", "")),
        ("a/y/d", package("d", "")),
    ]);

    assert_eq!(members(&fs), strings(&["a/x/c", "a/y/c"]));
}

#[test]
fn a_literal_member_below_an_excluded_path_stays_a_member() {
    let fs = layout(&[
        (
            "",
            "[workspace]\nmembers = [\"tools/x\"]\nexclude = [\"tools\"]\n".to_string(),
        ),
        ("tools/x", package("x", "")),
        ("tools/y", package("y", "")),
    ]);

    assert_eq!(members(&fs), strings(&["tools/x"]));
}

#[test]
fn path_dependencies_below_the_root_become_members_unless_excluded() {
    let fs = layout(&[
        (
            "",
            package(
                "root",
                "\n[workspace]\nmembers = [\"crates/a\"]\nexclude = [\"crates/ex\"]\n\n[dependencies]\nrdep = { path = \"libs/rdep\" }\n",
            ),
        ),
        (
            "crates/a",
            package(
                "a",
                "\n[dependencies]\nb = { path = \"../b\" }\nex = { path = \"../ex\" }\nout = { path = \"../../../out\" }\n\n[dev-dependencies]\nd = { path = \"../d\" }\n\n[build-dependencies]\nbd = { path = \"../bd\" }\n\n[target.'cfg(unix)'.dependencies]\ntg = { path = \"../tg\" }\n",
            ),
        ),
        ("crates/b", package("b", "")),
        ("crates/b/nested", package("n", "")),
        ("crates/c", package("c", "")),
        ("crates/d", package("d", "")),
        ("crates/bd", package("bd", "")),
        ("crates/tg", package("tg", "")),
        ("crates/ex", package("ex", "")),
        ("libs/rdep", package("rdep", "")),
    ]);

    assert_eq!(
        members(&fs),
        strings(&[
            "",
            "crates/a",
            "libs/rdep",
            "crates/b",
            "crates/d",
            "crates/bd",
            "crates/tg",
        ])
    );
}

#[test]
fn a_path_dependency_of_a_path_dependency_is_a_member() {
    let fs = layout(&[
        (
            "",
            package(
                "root",
                "\n[workspace]\n\n[dependencies]\nsib = { path = \"crates/sib\" }\n",
            ),
        ),
        (
            "crates/sib",
            package(
                "sib",
                "\n[dependencies]\ndeep = { path = \"../../deep/deep\" }\n",
            ),
        ),
        ("deep/deep", package("deep", "")),
    ]);

    assert_eq!(members(&fs), strings(&["", "crates/sib", "deep/deep"]));
}

#[test]
fn an_inherited_path_dependency_is_a_member() {
    let fs = layout(&[
        (
            "",
            "[workspace]\nmembers = [\"crates/a\"]\n\n[workspace.dependencies]\nw = { path = \"libs/w\" }\n"
                .to_string(),
        ),
        (
            "crates/a",
            package("a", "\n[dependencies]\nw = { workspace = true }\n"),
        ),
        ("libs/w", package("w", "")),
    ]);

    assert_eq!(members(&fs), strings(&["crates/a", "libs/w"]));
}

#[test]
fn a_path_dependency_outside_the_root_is_not_a_member() {
    let mut fs = layout(&[
        (
            "",
            package(
                "root",
                "\n[workspace]\nmembers = [\"crates/a\"]\n\n[dependencies]\nop = { path = \"../out\" }\n",
            ),
        ),
        ("crates/a", package("a", "")),
    ]);
    fs.add_file("/out/Cargo.toml", &package("op", ""));

    assert_eq!(members(&fs), strings(&["", "crates/a"]));
}

#[test]
fn the_root_package_comes_first_and_a_dot_member_is_not_repeated() {
    let fs = layout(&[
        (
            "",
            package("root", "\n[workspace]\nmembers = [\"crates/a\", \".\"]\n"),
        ),
        ("crates/a", package("a", "")),
    ]);

    assert_eq!(members(&fs), strings(&["crates/a", ""]));
}

#[test]
fn a_repository_without_a_root_manifest_has_no_workspace() {
    let fs = layout(&[("crates/a", package("a", ""))]);

    assert_eq!(cargo_member_dirs(&PathBuf::from("/ws"), &fs), None);
}

#[test]
fn an_excluded_path_dependency_below_a_literal_member_stays_a_member() {
    let fs = layout(&[
        (
            "",
            "[workspace]\nmembers = [\"crates/a\"]\nexclude = [\"crates/a/sub\"]\n".to_string(),
        ),
        (
            "crates/a",
            package("a", "\n[dependencies]\nsub = { path = \"sub\" }\n"),
        ),
        ("crates/a/sub", package("sub", "")),
    ]);

    assert_eq!(members(&fs), strings(&["crates/a", "crates/a/sub"]));
}

#[test]
fn an_excluded_path_dependency_below_a_glob_member_is_not_a_member() {
    let fs = layout(&[
        (
            "",
            "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/a/sub\"]\n".to_string(),
        ),
        (
            "crates/a",
            package("a", "\n[dependencies]\nsub = { path = \"sub\" }\n"),
        ),
        ("crates/a/sub", package("sub", "")),
    ]);

    assert_eq!(members(&fs), strings(&["crates/a"]));
}

#[test]
fn a_member_outside_the_root_does_not_take_the_path_of_the_root() {
    use soll_core::WorkspaceDiscovery;
    use soll_discovery::CargoWorkspaceDiscovery;

    let mut fs = MemoryFs::new();
    fs.add_file(
        "/ws/Cargo.toml",
        "[workspace]\nmembers = [\"a\", \"../out\"]\n",
    );
    fs.add_file("/ws/a/Cargo.toml", &package("a", ""));
    fs.add_file(
        "/out/Cargo.toml",
        &package("out", "workspace = \"../ws\"\n"),
    );

    let topology = CargoWorkspaceDiscovery
        .discover(Path::new("/ws"), &fs)
        .expect("discover does not fail");

    let paths: Vec<String> = topology
        .packages()
        .iter()
        .map(|package| format!("{}={}", package.name, package.path.display()))
        .collect();
    assert_eq!(paths, strings(&["a=a"]));
}
