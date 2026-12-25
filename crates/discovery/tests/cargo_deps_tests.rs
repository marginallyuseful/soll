//! Tests for Cargo dependency mapping (`build_cargo_crate_map`).
//!
//! Covers: prod deps, dev deps, path-only filtering, relative path resolution,
//! hyphen-to-underscore normalisation, dependency renaming via `package` key,
//! and non-standard library source paths via `[lib] path`.
//!
//! All tests use [`MemoryFs`] so no real filesystem access occurs.

use soll_core::MemoryFs;
use soll_discovery::cargo::build_cargo_crate_map;
use std::path::Path;

mod cargo_deps {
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
    fn no_cargo_toml_returns_empty_map() {
        let fs = MemoryFs::new();
        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        assert!(
            map.is_empty(),
            "crate map should be empty when no Cargo.toml exists"
        );
    }

    // ── Single-crate project with no deps ────────────────────────────────

    #[test]
    fn single_crate_no_deps_yields_entry_with_empty_dep_maps() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                "[package]\nname = \"my-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("/project/src/lib.rs", "// lib"),
        ]);

        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        assert_eq!(map.len(), 1);

        let meta = map.get("my_app").expect("crate 'my_app' not found in map");
        assert!(
            meta.prod_deps.is_empty(),
            "no [dependencies] should yield empty prod_deps"
        );
        assert!(
            meta.dev_deps.is_empty(),
            "no [dev-dependencies] should yield empty dev_deps"
        );
    }

    // ── Hyphen-to-underscore normalisation ────────────────────────────────

    #[test]
    fn crate_name_hyphens_normalised_to_underscores_in_map_key() {
        let fs = vfs(&[(
            "/project/Cargo.toml",
            "[package]\nname = \"my-cool-lib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )]);

        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        assert!(
            map.get("my_cool_lib").is_some(),
            "hyphenated crate name should be normalised with underscores"
        );
        assert!(
            map.get("my-cool-lib").is_none(),
            "original hyphenated name should not appear as a key"
        );
    }

    // ── prod_deps via [dependencies] path entries ─────────────────────────

    #[test]
    fn path_dependency_appears_in_prod_deps() {
        let fs = vfs(&[
            (
                "/project/Cargo.toml",
                r#"
[package]
name = "my-app"
version = "0.1.0"
edition = "2021"

[dependencies]
soll-core = { path = "../core" }
"#,
            ),
            (
                "/project/../core/Cargo.toml",
                "[package]\nname = \"soll-core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
        ]);

        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        let meta = map.get("my_app").expect("crate 'my_app' not found");

        assert!(
            meta.prod_deps.contains_key("soll_core"),
            "path dep 'soll-core' should be in prod_deps as 'soll_core'"
        );
        assert!(
            meta.dev_deps.is_empty(),
            "prod dep should not appear in dev_deps"
        );
    }

    #[test]
    fn prod_dep_path_is_resolved_relative_to_crate_dir() {
        let fs = vfs(&[
            (
                "/workspace/Cargo.toml",
                "[workspace]\nmembers = [\"crates/app\", \"crates/core\"]\n",
            ),
            (
                "/workspace/crates/app/Cargo.toml",
                r#"
[package]
name = "app"
version = "0.1.0"
edition = "2021"

[dependencies]
core = { path = "../core" }
"#,
            ),
            (
                "/workspace/crates/core/Cargo.toml",
                "[package]\nname = \"core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
        ]);

        let map = build_cargo_crate_map(Path::new("/workspace"), &fs);
        let meta = map.get("app").expect("crate 'app' not found");

        let resolved = meta.prod_deps.get("core").expect("dep 'core' not found");
        // Path should be absolute and resolve to /workspace/crates/core
        assert!(
            resolved.ends_with("crates/core"),
            "resolved dep path should end with 'crates/core', got: {}",
            resolved.display()
        );
        assert!(
            resolved.is_absolute(),
            "resolved dep path should be absolute, got: {}",
            resolved.display()
        );
    }

    // ── dev_deps via [dev-dependencies] path entries ──────────────────────

    #[test]
    fn path_dev_dependency_appears_in_dev_deps() {
        let fs = vfs(&[(
            "/project/Cargo.toml",
            r#"
[package]
name = "my-lib"
version = "0.1.0"
edition = "2021"

[dev-dependencies]
test-utils = { path = "../test-utils" }
"#,
        )]);

        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        let meta = map.get("my_lib").expect("crate 'my_lib' not found");

        assert!(
            meta.dev_deps.contains_key("test_utils"),
            "path dev-dep 'test-utils' should be in dev_deps as 'test_utils'"
        );
        assert!(
            meta.prod_deps.is_empty(),
            "dev dep should not appear in prod_deps"
        );
    }

    // ── Dependency renaming via `package` key ─────────────────────────────

    #[test]
    fn renamed_dependency_uses_local_name_as_key() {
        let fs = vfs(&[(
            "/project/Cargo.toml",
            r#"
[package]
name = "my-app"
version = "0.1.0"
edition = "2021"

[dependencies]
my_serde = { package = "serde", path = "../serde" }
"#,
        )]);

        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        let meta = map.get("my_app").expect("crate 'my_app' not found");

        assert!(
            meta.prod_deps.contains_key("my_serde"),
            "renamed dep should be keyed by local name 'my_serde', not 'serde'"
        );
        assert!(
            !meta.prod_deps.contains_key("serde"),
            "package name 'serde' must not appear as a key when renamed"
        );
    }

    // ── Non-path deps are filtered out ────────────────────────────────────

    #[test]
    fn registry_dep_without_path_is_excluded_from_maps() {
        let fs = vfs(&[(
            "/project/Cargo.toml",
            r#"
[package]
name = "my-app"
version = "0.1.0"
edition = "2021"

[dependencies]
serde = "1"
local-dep = { path = "../local" }
"#,
        )]);

        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        let meta = map.get("my_app").expect("crate 'my_app' not found");

        assert!(
            !meta.prod_deps.contains_key("serde"),
            "registry dep without path should be excluded"
        );
        assert!(
            meta.prod_deps.contains_key("local_dep"),
            "path dep 'local-dep' should be present as 'local_dep'"
        );
    }

    // ── Non-standard [lib] path ───────────────────────────────────────────

    #[test]
    fn custom_lib_path_stored_in_lib_path_field() {
        let fs = vfs(&[(
            "/project/Cargo.toml",
            r#"
[package]
name = "my-lib"
version = "0.1.0"
edition = "2021"

[lib]
path = "src/core.rs"
"#,
        )]);

        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        let meta = map.get("my_lib").expect("crate 'my_lib' not found");

        assert_eq!(
            meta.lib_path.as_deref(),
            Some("src/core.rs"),
            "non-standard [lib] path should be captured in lib_path"
        );
    }

    #[test]
    fn no_custom_lib_path_leaves_lib_path_none() {
        let fs = vfs(&[(
            "/project/Cargo.toml",
            "[package]\nname = \"my-lib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )]);

        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        let meta = map.get("my_lib").expect("crate 'my_lib' not found");

        assert!(
            meta.lib_path.is_none(),
            "lib_path should be None when no [lib] path is specified"
        );
    }

    // ── Workspace crate map covers all members ────────────────────────────

    #[test]
    fn workspace_crate_map_includes_all_members() {
        let fs = vfs(&[
            (
                "/workspace/Cargo.toml",
                "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n",
            ),
            (
                "/workspace/crates/alpha/Cargo.toml",
                r#"
[package]
name = "alpha"
version = "0.1.0"
edition = "2021"

[dependencies]
beta = { path = "../beta" }
"#,
            ),
            (
                "/workspace/crates/beta/Cargo.toml",
                "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
        ]);

        let map = build_cargo_crate_map(Path::new("/workspace"), &fs);
        assert_eq!(
            map.len(),
            2,
            "workspace crate map should have an entry for each member"
        );
        assert!(map.get("alpha").is_some(), "'alpha' missing from crate map");
        assert!(map.get("beta").is_some(), "'beta' missing from crate map");

        let alpha = map.get("alpha").unwrap();
        assert!(
            alpha.prod_deps.contains_key("beta"),
            "alpha should declare 'beta' as a prod dep"
        );
    }

    #[test]
    fn workspace_crate_map_includes_the_root_package_and_its_path_deps() {
        let fs = vfs(&[
            (
                "/workspace/Cargo.toml",
                "[package]\nname = \"rootpkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nalpha = { path = \"crates/alpha\" }\n\n[workspace]\nmembers = [\"crates/alpha\"]\n",
            ),
            (
                "/workspace/crates/alpha/Cargo.toml",
                "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
        ]);

        let map = build_cargo_crate_map(Path::new("/workspace"), &fs);

        assert_eq!(map.len(), 2);
        let root = map.get("rootpkg").expect("root package missing");
        assert!(root.prod_deps.contains_key("alpha"));
    }

    // ── Both prod and dev deps coexist ────────────────────────────────────

    #[test]
    fn both_prod_and_dev_deps_populated_independently() {
        let fs = vfs(&[(
            "/project/Cargo.toml",
            r#"
[package]
name = "my-crate"
version = "0.1.0"
edition = "2021"

[dependencies]
dep-a = { path = "../dep-a" }

[dev-dependencies]
dep-b = { path = "../dep-b" }
"#,
        )]);

        let map = build_cargo_crate_map(Path::new("/project"), &fs);
        let meta = map.get("my_crate").expect("crate 'my_crate' not found");

        assert!(
            meta.prod_deps.contains_key("dep_a"),
            "dep-a should be in prod_deps"
        );
        assert!(
            !meta.prod_deps.contains_key("dep_b"),
            "dep-b should NOT be in prod_deps"
        );
        assert!(
            meta.dev_deps.contains_key("dep_b"),
            "dep-b should be in dev_deps"
        );
        assert!(
            !meta.dev_deps.contains_key("dep_a"),
            "dep-a should NOT be in dev_deps"
        );
    }

    const RENAMED_WORKSPACE: [(&str, &str); 3] = [
        (
            "/workspace/Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.dependencies]\ncx = { package = \"corex\", path = \"crates/corex\" }\nreg = { version = \"1\" }\n",
        ),
        (
            "/workspace/crates/top/Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ncx = { workspace = true }\nreg = { workspace = true }\n\n[dev-dependencies]\ncx = { workspace = true }\n",
        ),
        (
            "/workspace/crates/corex/Cargo.toml",
            "[package]\nname = \"corex\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
    ];

    #[test]
    fn an_inherited_path_dependency_appears_in_prod_and_dev_deps() {
        let fs = vfs(&RENAMED_WORKSPACE);
        let map = build_cargo_crate_map(Path::new("/workspace"), &fs);
        let top = map.get("top").expect("top must be in the crate map");
        let corex = Path::new("/workspace/crates/corex");
        assert_eq!(top.prod_deps.get("cx").map(|p| p.as_path()), Some(corex));
        assert_eq!(top.dev_deps.get("cx").map(|p| p.as_path()), Some(corex));
    }

    #[test]
    fn an_inherited_path_dependency_appears_in_the_legacy_crate_map() {
        let fs = vfs(&RENAMED_WORKSPACE);
        let map =
            soll_discovery::cargo_legacy::legacy_cargo_crate_map(Path::new("/workspace"), &fs);
        let top = map.get("top").expect("top must be in the crate map");
        let corex = Path::new("/workspace/crates/corex");
        assert_eq!(top.prod_deps.get("cx").map(|p| p.as_path()), Some(corex));
    }

    #[test]
    fn an_inherited_registry_dependency_is_excluded_from_maps() {
        let fs = vfs(&RENAMED_WORKSPACE);
        let map = build_cargo_crate_map(Path::new("/workspace"), &fs);
        let top = map.get("top").expect("top must be in the crate map");
        assert!(!top.prod_deps.contains_key("reg"));
    }
}
