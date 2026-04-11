//! Affected package and file-level test filter computation.
//!
//! Shells out to `filescope affected --base HEAD` to determine which files
//! are affected by uncommitted changes, then either:
//! - Maps affected files to Cargo package names (crate-level filtering), or
//! - Derives per-file nextest filter expressions (file-level filtering).
//!
//! Used by `cargo xtask verify --affected` to scope `cargo nextest` to only
//! the tests that matter.

use std::path::Path;

/// The result of computing affected targets — either package names for
/// crate-level filtering or a nextest filter expression for file-level filtering.
pub(crate) enum AffectedTargets {
    /// Crate-level: run all tests in these packages via `-p pkg1 -p pkg2`.
    Packages(Vec<String>),
    /// File-level: run only matching tests via `-E '<expression>'`.
    FilterExpression(String),
}

/// Runs `filescope affected --base HEAD` and returns either a nextest filter
/// expression (file-level) or a list of affected package names (crate-level
/// fallback).
///
/// Attempts file-level filtering first. Falls back to crate-level when no
/// test files are found among the affected set.
pub(crate) fn compute_affected_targets() -> Result<AffectedTargets, String> {
    let workspace_root = crate::task_model::find_workspace_root()?;

    // Get dirty files from git (uncommitted changes against HEAD).
    let changed_files = git_dirty_files(&workspace_root)?;
    if changed_files.is_empty() {
        return Ok(AffectedTargets::Packages(vec![]));
    }

    // Build the filescope command with explicit --changed files.
    let mut cmd_args = vec!["run", "--release", "--bin", "filescope", "--", "affected"];
    cmd_args.push("--changed");
    let changed_refs: Vec<&str> = changed_files.iter().map(|s| s.as_str()).collect();
    cmd_args.extend(changed_refs.iter());

    let output = std::process::Command::new("cargo")
        .args(&cmd_args)
        .current_dir(&workspace_root)
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("failed to run filescope: {e}"))?;

    if !output.status.success() {
        return Err(format!(
            "filescope affected exited with code {}",
            output.status.code().unwrap_or(-1)
        ));
    }

    let json =
        String::from_utf8(output.stdout).map_err(|e| format!("filescope output not UTF-8: {e}"))?;

    let files = parse_affected_files(&json)?;

    // Try file-level filtering first.
    let filter_expr = build_nextest_filter(&files, &workspace_root);
    if !filter_expr.is_empty() {
        return Ok(AffectedTargets::FilterExpression(filter_expr));
    }

    // Fall back to crate-level filtering.
    Ok(AffectedTargets::Packages(map_files_to_packages(
        &files,
        &workspace_root,
    )))
}

/// Builds a nextest filter expression from affected file paths.
///
/// For each `.rs` file that likely contains tests, derives its module path
/// and package name, then constructs a filter component. Components are joined
/// with `|` to form a single `-E` expression.
///
/// Returns an empty string if no test files are found.
fn build_nextest_filter(files: &[String], workspace_root: &Path) -> String {
    let mut components = Vec::new();
    let mut seen_full_packages = std::collections::HashSet::new();

    for file in files {
        if !file.ends_with(".rs") {
            continue;
        }

        // Quick test presence check: look for #[test] or #[cfg(test)] as actual
        // attributes (line starts with the attribute, not in doc comments).
        let abs_path = workspace_root.join(file);
        let has_tests = match std::fs::read_to_string(&abs_path) {
            Ok(content) => content.lines().any(|line| {
                let t = line.trim();
                t == "#[test]" || t.starts_with("#[cfg(test)]")
            }),
            Err(_) => false,
        };
        if !has_tests {
            continue;
        }

        let Some(module_path) = derive_module_path(file) else {
            continue;
        };
        let Some(pkg_name) = resolve_package_name(file, workspace_root) else {
            continue;
        };

        if module_path.is_empty() {
            // Root module (lib.rs/main.rs): include entire package.
            if seen_full_packages.insert(pkg_name.clone()) {
                components.push(format!("package({pkg_name})"));
            }
        } else if !seen_full_packages.contains(&pkg_name) {
            components.push(format!("package({pkg_name}) & test(/^{module_path}::/)"));
        }
    }

    components.join(" | ")
}

/// Derives the Rust module path from a root-relative file path.
///
/// Finds the `src/` segment, strips it, removes the `.rs` extension, and
/// handles special cases (`lib.rs`, `main.rs`, `mod.rs`).
fn derive_module_path(root_relative_path: &str) -> Option<String> {
    let after_src = if let Some(idx) = root_relative_path.find("/src/") {
        &root_relative_path[idx + "/src/".len()..]
    } else if let Some(rest) = root_relative_path.strip_prefix("src/") {
        rest
    } else {
        return None;
    };

    let without_ext = after_src.strip_suffix(".rs")?;

    if without_ext == "lib" || without_ext == "main" {
        return Some(String::new());
    }

    if let Some(parent) = without_ext.strip_suffix("/mod") {
        return Some(parent.replace('/', "::"));
    }
    if without_ext == "mod" {
        return Some(String::new());
    }

    Some(without_ext.replace('/', "::"))
}

/// Resolves the Cargo package name for a file path.
fn resolve_package_name(file: &str, workspace_root: &Path) -> Option<String> {
    let parts: Vec<&str> = file.split('/').collect();
    if parts.len() < 3 || parts[0] != "crates" {
        return None;
    }
    let cargo_toml = workspace_root
        .join("crates")
        .join(parts[1])
        .join("Cargo.toml");
    read_package_name(&cargo_toml)
}

/// Returns root-relative paths of files with uncommitted changes.
///
/// Runs `git diff --name-only HEAD` to get modified tracked files and
/// `git ls-files --others --exclude-standard` for new untracked files.
fn git_dirty_files(workspace_root: &Path) -> Result<Vec<String>, String> {
    let diff_output = std::process::Command::new("git")
        .args(["diff", "--name-only", "HEAD"])
        .current_dir(workspace_root)
        .output()
        .map_err(|e| format!("failed to run git diff: {e}"))?;

    let mut files: Vec<String> = String::from_utf8_lossy(&diff_output.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect();

    // Also include untracked files (new files not yet committed).
    let untracked = std::process::Command::new("git")
        .args(["ls-files", "--others", "--exclude-standard"])
        .current_dir(workspace_root)
        .output()
        .map_err(|e| format!("failed to run git ls-files: {e}"))?;

    files.extend(
        String::from_utf8_lossy(&untracked.stdout)
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string()),
    );

    files.sort();
    files.dedup();
    Ok(files)
}

/// Parses the `data.files` array from filescope's JSON output envelope.
fn parse_affected_files(json: &str) -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct Envelope {
        data: Option<Data>,
    }
    #[derive(serde::Deserialize)]
    struct Data {
        files: Vec<String>,
    }

    let envelope: Envelope =
        serde_json::from_str(json).map_err(|e| format!("failed to parse filescope JSON: {e}"))?;

    let data = envelope
        .data
        .ok_or_else(|| "filescope output missing 'data' field".to_string())?;

    Ok(data.files)
}

/// Maps root-relative file paths to their owning Cargo package names.
fn map_files_to_packages(files: &[String], workspace_root: &Path) -> Vec<String> {
    let mut seen_dirs = std::collections::HashSet::new();
    let mut packages = Vec::new();

    for file in files {
        let parts: Vec<&str> = file.split('/').collect();
        if parts.len() < 3 || parts[0] != "crates" {
            continue;
        }
        let crate_dir = format!("crates/{}", parts[1]);
        if !seen_dirs.insert(crate_dir.clone()) {
            continue;
        }
        let cargo_toml = workspace_root.join(&crate_dir).join("Cargo.toml");
        if let Some(name) = read_package_name(&cargo_toml) {
            packages.push(name);
        }
    }

    packages.sort();
    packages
}

/// Reads the `[package] name` field from a Cargo.toml file.
fn read_package_name(path: &Path) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;

    #[derive(serde::Deserialize)]
    struct CargoToml {
        package: Option<Package>,
    }
    #[derive(serde::Deserialize)]
    struct Package {
        name: String,
    }

    let parsed: CargoToml = toml::from_str(&content).ok()?;
    parsed.package.map(|p| p.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- parse_affected_files tests ---

    #[test]
    fn parse_affected_files_extracts_paths() {
        let json = r#"{"data":{"files":["crates/core/src/lib.rs","crates/parser/src/rust.rs"],"changedFiles":[],"changedPackages":[],"nodeCount":10,"edgeCount":5},"errors":[],"timing":{"totalMs":50}}"#;
        let files = parse_affected_files(json).unwrap();
        assert_eq!(
            files,
            vec!["crates/core/src/lib.rs", "crates/parser/src/rust.rs"]
        );
    }

    #[test]
    fn parse_affected_files_empty_array() {
        let json = r#"{"data":{"files":[],"changedFiles":[],"changedPackages":[],"nodeCount":10,"edgeCount":5},"errors":[],"timing":{"totalMs":50}}"#;
        let files = parse_affected_files(json).unwrap();
        assert!(files.is_empty());
    }

    #[test]
    fn parse_affected_files_invalid_json_returns_err() {
        let result = parse_affected_files("not json");
        assert!(result.is_err());
    }

    #[test]
    fn parse_affected_files_missing_data_field_returns_err() {
        let json = r#"{"data":null,"errors":[]}"#;
        let result = parse_affected_files(json);
        assert!(result.is_err());
    }

    // --- map_files_to_packages tests ---

    #[test]
    fn map_files_to_packages_extracts_crate_packages() {
        let workspace = tempfile::tempdir().unwrap();
        let crate_dir = workspace.path().join("crates/parser");
        std::fs::create_dir_all(&crate_dir).unwrap();
        std::fs::write(
            crate_dir.join("Cargo.toml"),
            "[package]\nname = \"filescope-parser\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();

        let files = vec!["crates/parser/src/rust.rs".to_string()];
        let packages = map_files_to_packages(&files, workspace.path());
        assert_eq!(packages, vec!["filescope-parser"]);
    }

    #[test]
    fn map_files_to_packages_deduplicates() {
        let workspace = tempfile::tempdir().unwrap();
        let crate_dir = workspace.path().join("crates/core");
        std::fs::create_dir_all(&crate_dir).unwrap();
        std::fs::write(
            crate_dir.join("Cargo.toml"),
            "[package]\nname = \"filescope-core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();

        let files = vec![
            "crates/core/src/lib.rs".to_string(),
            "crates/core/src/types.rs".to_string(),
        ];
        let packages = map_files_to_packages(&files, workspace.path());
        assert_eq!(packages, vec!["filescope-core"]);
    }

    #[test]
    fn map_files_to_packages_skips_non_crate_files() {
        let workspace = tempfile::tempdir().unwrap();
        let files = vec!["README.md".to_string(), "docs/concept.md".to_string()];
        let packages = map_files_to_packages(&files, workspace.path());
        assert!(packages.is_empty());
    }

    #[test]
    fn map_files_to_packages_handles_multiple_crates() {
        let workspace = tempfile::tempdir().unwrap();
        for (dir, name) in [
            ("crates/core", "filescope-core"),
            ("crates/parser", "filescope-parser"),
        ] {
            let crate_dir = workspace.path().join(dir);
            std::fs::create_dir_all(&crate_dir).unwrap();
            std::fs::write(
                crate_dir.join("Cargo.toml"),
                format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            )
            .unwrap();
        }

        let files = vec![
            "crates/core/src/lib.rs".to_string(),
            "crates/parser/src/rust.rs".to_string(),
        ];
        let packages = map_files_to_packages(&files, workspace.path());
        assert_eq!(packages, vec!["filescope-core", "filescope-parser"]);
    }

    #[test]
    fn map_files_to_packages_skips_crate_with_missing_cargo_toml() {
        let workspace = tempfile::tempdir().unwrap();
        let files = vec!["crates/missing/src/lib.rs".to_string()];
        let packages = map_files_to_packages(&files, workspace.path());
        assert!(packages.is_empty());
    }

    #[test]
    fn map_files_to_packages_returns_sorted() {
        let workspace = tempfile::tempdir().unwrap();
        for (dir, name) in [
            ("crates/parser", "filescope-parser"),
            ("crates/core", "filescope-core"),
        ] {
            let crate_dir = workspace.path().join(dir);
            std::fs::create_dir_all(&crate_dir).unwrap();
            std::fs::write(
                crate_dir.join("Cargo.toml"),
                format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            )
            .unwrap();
        }

        let files = vec![
            "crates/parser/src/lib.rs".to_string(),
            "crates/core/src/lib.rs".to_string(),
        ];
        let packages = map_files_to_packages(&files, workspace.path());
        assert_eq!(packages, vec!["filescope-core", "filescope-parser"]);
    }

    // --- derive_module_path tests ---

    #[test]
    fn module_path_regular_file() {
        assert_eq!(
            derive_module_path("crates/parser/src/rust.rs"),
            Some("rust".to_string())
        );
    }

    #[test]
    fn module_path_lib_rs() {
        assert_eq!(
            derive_module_path("crates/core/src/lib.rs"),
            Some(String::new())
        );
    }

    #[test]
    fn module_path_main_rs() {
        assert_eq!(
            derive_module_path("crates/cli/src/main.rs"),
            Some(String::new())
        );
    }

    #[test]
    fn module_path_nested() {
        assert_eq!(
            derive_module_path("crates/graph/src/reducer/builtins/rust.rs"),
            Some("reducer::builtins::rust".to_string())
        );
    }

    #[test]
    fn module_path_mod_rs() {
        assert_eq!(
            derive_module_path("crates/parser/src/utils/mod.rs"),
            Some("utils".to_string())
        );
    }

    #[test]
    fn module_path_no_src_segment() {
        assert_eq!(derive_module_path("tests/integration.rs"), None);
    }

    // --- build_nextest_filter tests ---

    #[test]
    fn nextest_filter_single_test_file() {
        let workspace = tempfile::tempdir().unwrap();
        // Create crate with Cargo.toml
        let crate_dir = workspace.path().join("crates/parser");
        let src_dir = crate_dir.join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(
            crate_dir.join("Cargo.toml"),
            "[package]\nname = \"filescope-parser\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        // Create a file with tests
        std::fs::write(
            src_dir.join("rust.rs"),
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn it_works() {}\n}\n",
        )
        .unwrap();

        let files = vec!["crates/parser/src/rust.rs".to_string()];
        let filter = build_nextest_filter(&files, workspace.path());
        assert_eq!(filter, "package(filescope-parser) & test(/^rust::/)");
    }

    #[test]
    fn nextest_filter_lib_rs_includes_whole_package() {
        let workspace = tempfile::tempdir().unwrap();
        let crate_dir = workspace.path().join("crates/core");
        let src_dir = crate_dir.join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(
            crate_dir.join("Cargo.toml"),
            "[package]\nname = \"filescope-core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(src_dir.join("lib.rs"), "#[cfg(test)]\nmod tests {}\n").unwrap();

        let files = vec!["crates/core/src/lib.rs".to_string()];
        let filter = build_nextest_filter(&files, workspace.path());
        assert_eq!(filter, "package(filescope-core)");
    }

    #[test]
    fn nextest_filter_skips_non_test_files() {
        let workspace = tempfile::tempdir().unwrap();
        let crate_dir = workspace.path().join("crates/core");
        let src_dir = crate_dir.join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(
            crate_dir.join("Cargo.toml"),
            "[package]\nname = \"filescope-core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        // File without tests
        std::fs::write(src_dir.join("types.rs"), "pub struct Foo;\n").unwrap();

        let files = vec!["crates/core/src/types.rs".to_string()];
        let filter = build_nextest_filter(&files, workspace.path());
        assert!(filter.is_empty());
    }

    #[test]
    fn nextest_filter_multiple_files_joined_with_or() {
        let workspace = tempfile::tempdir().unwrap();
        for (dir, name) in [
            ("crates/core", "filescope-core"),
            ("crates/parser", "filescope-parser"),
        ] {
            let crate_dir = workspace.path().join(dir);
            let src_dir = crate_dir.join("src");
            std::fs::create_dir_all(&src_dir).unwrap();
            std::fs::write(
                crate_dir.join("Cargo.toml"),
                format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            )
            .unwrap();
            std::fs::write(
                src_dir.join("foo.rs"),
                "#[cfg(test)]\nmod tests {\n    #[test]\n    fn it() {}\n}\n",
            )
            .unwrap();
        }

        let files = vec![
            "crates/core/src/foo.rs".to_string(),
            "crates/parser/src/foo.rs".to_string(),
        ];
        let filter = build_nextest_filter(&files, workspace.path());
        assert!(filter.contains("package(filescope-core) & test(/^foo::/)"));
        assert!(filter.contains("package(filescope-parser) & test(/^foo::/)"));
        assert!(filter.contains(" | "));
    }

    #[test]
    fn nextest_filter_lib_rs_subsumes_module_in_same_crate() {
        let workspace = tempfile::tempdir().unwrap();
        let crate_dir = workspace.path().join("crates/core");
        let src_dir = crate_dir.join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(
            crate_dir.join("Cargo.toml"),
            "[package]\nname = \"filescope-core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(src_dir.join("lib.rs"), "#[cfg(test)]\nmod tests {}\n").unwrap();
        std::fs::write(
            src_dir.join("foo.rs"),
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn it() {}\n}\n",
        )
        .unwrap();

        let files = vec![
            "crates/core/src/lib.rs".to_string(),
            "crates/core/src/foo.rs".to_string(),
        ];
        let filter = build_nextest_filter(&files, workspace.path());
        // lib.rs triggers full package — no module-level filter for foo.rs
        assert_eq!(filter, "package(filescope-core)");
    }
}
