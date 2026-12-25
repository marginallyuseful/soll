//! Tests for [`CargoWorkspaceDiscovery`].
//!
//! All tests use [`MemoryFs`] so no real filesystem access occurs.
//! Covers: missing manifest, single-crate, regular workspace, virtual workspace,
//! glob expansion, and entry-point detection (src/lib.rs vs src/main.rs).

use soll_core::{MemoryFs, WorkspaceDiscovery};
use soll_discovery::CargoWorkspaceDiscovery;
use std::path::Path;

mod cargo_discovery {
    use super::*;

    fn vfs(files: &[(&str, &str)]) -> MemoryFs {
        let mut fs = MemoryFs::new();
        for (path, content) in files {
            fs.add_file(path, content);
        }
        fs
    }

    // ── No Cargo.toml ──────────────────────────────────────────────────────

    #[test]
    fn no_cargo_toml_returns_empty_topology() {
        let fs = MemoryFs::new();
        let discovery = CargoWorkspaceDiscovery;

        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        assert!(
            topology.is_empty(),
            "topology should be empty when no Cargo.toml exists"
        );
    }

    // ── Single-crate project ───────────────────────────────────────────────

    #[test]
    fn single_crate_normalised_to_one_package_topology() {
        let fs = vfs(&[(
            "/project/Cargo.toml",
            "[package]\nname = \"my-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        assert_eq!(topology.len(), 1, "single crate must yield one package");
        let pkg = topology
            .find_by_name("my-app")
            .expect("package 'my-app' not found");
        assert_eq!(pkg.name, "my-app");
        assert_eq!(pkg.path.to_string_lossy(), ".");
    }

    #[test]
    fn single_crate_with_lib_rs_sets_source_entry() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[package]\nname = \"my-lib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("/project/src/lib.rs", "// lib"),
        ]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        let pkg = topology.find_by_name("my-lib").expect("package not found");
        assert_eq!(
            pkg.source_entry.as_deref(),
            Some("src/lib.rs"),
            "source_entry should be src/lib.rs when the file exists"
        );
        assert!(
            pkg.main_entry.is_none(),
            "main_entry should be None for a lib crate"
        );
    }

    #[test]
    fn single_crate_with_main_rs_only_sets_main_entry() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[package]\nname = \"my-bin\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("/project/src/main.rs", "fn main() {}"),
        ]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        let pkg = topology.find_by_name("my-bin").expect("package not found");
        assert_eq!(
            pkg.main_entry.as_deref(),
            Some("src/main.rs"),
            "main_entry should be src/main.rs when only main.rs exists"
        );
        assert!(
            pkg.source_entry.is_none(),
            "source_entry should be None when only main.rs exists"
        );
    }

    #[test]
    fn single_crate_with_both_entries_prefers_lib_rs_for_source_entry() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[package]\nname = \"mixed\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("/project/src/lib.rs", "// lib"),
            ("/project/src/main.rs", "fn main() {}"),
        ]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        let pkg = topology.find_by_name("mixed").expect("package not found");
        assert_eq!(
            pkg.source_entry.as_deref(),
            Some("src/lib.rs"),
            "source_entry should be src/lib.rs when both entry points exist"
        );
        // main_entry is not set when lib.rs is present (lib takes precedence)
        assert!(
            pkg.main_entry.is_none(),
            "main_entry should be None when src/lib.rs is present"
        );
    }

    // ── Regular workspace ──────────────────────────────────────────────────

    #[test]
    fn workspace_with_explicit_members_discovers_all_packages() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n",
            ),
            (
                "/project/crates/alpha/Cargo.toml",
                "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            (
                "/project/crates/beta/Cargo.toml",
                "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
        ]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        assert_eq!(topology.len(), 2);
        assert!(topology.find_by_name("alpha").is_some(), "alpha not found");
        assert!(topology.find_by_name("beta").is_some(), "beta not found");

        let alpha = topology.find_by_name("alpha").unwrap();
        assert_eq!(alpha.path.to_string_lossy(), "crates/alpha");
    }

    // ── Virtual workspace ──────────────────────────────────────────────────

    #[test]
    fn virtual_workspace_without_package_discovers_members() {
        // Virtual workspace: [workspace] without [package]
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[workspace]\nmembers = [\"services/api\"]\n",
            ),
            (
                "/project/services/api/Cargo.toml",
                "[package]\nname = \"api\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
        ]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        assert_eq!(topology.len(), 1);
        let pkg = topology.find_by_name("api").expect("'api' not found");
        assert_eq!(pkg.path.to_string_lossy(), "services/api");
    }

    // ── Glob expansion ─────────────────────────────────────────────────────

    #[test]
    fn workspace_with_glob_members_expands_directories() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[workspace]\nmembers = [\"crates/*\"]\n",
            ),
            (
                "/project/crates/core/Cargo.toml",
                "[package]\nname = \"core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            (
                "/project/crates/utils/Cargo.toml",
                "[package]\nname = \"utils\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
        ]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        assert_eq!(topology.len(), 2, "glob should expand to 2 packages");
        assert!(topology.find_by_name("core").is_some(), "'core' not found");
        assert!(
            topology.find_by_name("utils").is_some(),
            "'utils' not found"
        );
    }

    #[test]
    fn glob_expansion_only_includes_dirs_with_cargo_toml() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[workspace]\nmembers = [\"crates/*\"]\n",
            ),
            (
                "/project/crates/has-manifest/Cargo.toml",
                "[package]\nname = \"has-manifest\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            // /project/crates/no-manifest/ is a directory with no Cargo.toml
            ("/project/crates/no-manifest/src/lib.rs", "// orphan"),
        ]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        assert_eq!(
            topology.len(),
            1,
            "directories without Cargo.toml must be excluded"
        );
        assert!(topology.find_by_name("has-manifest").is_some());
    }

    // ── Member entry points ────────────────────────────────────────────────

    #[test]
    fn workspace_member_entry_points_are_detected() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[workspace]\nmembers = [\"crates/mylib\"]\n",
            ),
            (
                "/project/crates/mylib/Cargo.toml",
                "[package]\nname = \"mylib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("/project/crates/mylib/src/lib.rs", "// lib"),
        ]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        let pkg = topology.find_by_name("mylib").expect("'mylib' not found");
        assert_eq!(
            pkg.source_entry.as_deref(),
            Some("src/lib.rs"),
            "source_entry should be src/lib.rs for workspace member"
        );
    }

    // ── Malformed Cargo.toml ───────────────────────────────────────────────

    #[test]
    fn malformed_cargo_toml_returns_empty_topology() {
        let fs = vfs(&[("/project/Cargo.toml", "this is not valid toml [[[[")]);

        let discovery = CargoWorkspaceDiscovery;
        let topology = discovery
            .discover(Path::new("/project"), &fs)
            .expect("discover must not error");

        assert!(
            topology.is_empty(),
            "malformed Cargo.toml should yield empty topology"
        );
    }

    const ROOT_PACKAGE: &str =
        "[package]\nname = \"rootpkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    const MEMBER_PACKAGE: &str =
        "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

    fn root_with_workspace(workspace: &str) -> MemoryFs {
        vfs(&[
            (
                "/project/Cargo.toml",
                &format!("{ROOT_PACKAGE}\n{workspace}"),
            ),
            ("/project/src/lib.rs", ""),
            ("/project/crates/alpha/Cargo.toml", MEMBER_PACKAGE),
            ("/project/crates/alpha/src/lib.rs", ""),
        ])
    }

    fn package_paths(fs: &MemoryFs) -> Vec<(String, String)> {
        let topology = CargoWorkspaceDiscovery
            .discover(Path::new("/project"), fs)
            .expect("discover must not error");
        topology
            .packages()
            .iter()
            .map(|pkg| (pkg.name.clone(), pkg.path.to_string_lossy().into_owned()))
            .collect()
    }

    fn pair(name: &str, path: &str) -> (String, String) {
        (name.to_string(), path.to_string())
    }

    #[test]
    fn root_package_with_explicit_members_is_added_to_the_topology() {
        let fs = root_with_workspace("[workspace]\nmembers = [\"crates/alpha\"]\n");

        assert_eq!(
            package_paths(&fs),
            vec![pair("rootpkg", "."), pair("alpha", "crates/alpha")]
        );
        let topology = CargoWorkspaceDiscovery
            .discover(Path::new("/project"), &fs)
            .unwrap();
        let root = topology.find_by_name("rootpkg").unwrap();
        assert_eq!(root.source_entry.as_deref(), Some("src/lib.rs"));
    }

    #[test]
    fn root_package_with_glob_members_is_added_to_the_topology() {
        let fs = root_with_workspace("[workspace]\nmembers = [\"crates/*\"]\n");

        assert_eq!(
            package_paths(&fs),
            vec![pair("rootpkg", "."), pair("alpha", "crates/alpha")]
        );
    }

    #[test]
    fn members_that_name_the_root_as_a_dot_give_one_root_package() {
        let fs = root_with_workspace("[workspace]\nmembers = [\".\", \"crates/alpha\"]\n");

        let paths = package_paths(&fs);

        assert_eq!(
            paths.iter().filter(|(name, _)| name == "rootpkg").count(),
            1
        );
        assert_eq!(paths.len(), 2);
    }

    #[test]
    fn root_package_with_exclude_is_added_to_the_topology() {
        let fs = root_with_workspace(
            "[workspace]\nmembers = [\"crates/alpha\"]\nexclude = [\"tools/standalone\"]\n",
        );

        assert_eq!(
            package_paths(&fs),
            vec![pair("rootpkg", "."), pair("alpha", "crates/alpha")]
        );
    }

    #[test]
    fn virtual_workspace_adds_no_root_package() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[workspace]\nmembers = [\"crates/alpha\"]\n",
            ),
            ("/project/crates/alpha/Cargo.toml", MEMBER_PACKAGE),
        ]);

        assert_eq!(package_paths(&fs), vec![pair("alpha", "crates/alpha")]);
    }
}
