//! Affected package computation for test selection.
//!
//! Shells out to `filescope affected --base HEAD` to determine which files
//! are affected by uncommitted changes, then maps those files to their owning
//! Cargo package names. Used by `cargo xtask verify --affected` to scope
//! `cargo nextest` to only affected crates.

use std::path::Path;

/// Runs `filescope affected --base HEAD` and returns the Cargo package names
/// of all affected crates.
///
/// Shells out to the `filescope` binary (built as part of the workspace),
/// parses its JSON output, and maps affected file paths to their owning
/// crate's package name via Cargo.toml. Returns a sorted, deduplicated list.
///
/// Returns `Err` if the filescope binary is unavailable, exits non-zero,
/// or produces unparseable output.
pub(crate) fn compute_affected_packages() -> Result<Vec<String>, String> {
    let workspace_root = crate::task_model::find_workspace_root()?;

    let output = std::process::Command::new("cargo")
        .args([
            "run",
            "--release",
            "--bin",
            "filescope",
            "--",
            "affected",
            "--base",
            "HEAD",
        ])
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
    Ok(map_files_to_packages(&files, &workspace_root))
}

/// Parses the `data.files` array from filescope's JSON output envelope.
///
/// Expects the standard `{"data": {"files": [...]}, ...}` format where
/// `files` is an array of root-relative path strings (non-explain mode).
/// Returns the list of root-relative file paths.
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
///
/// Extracts the crate directory from each path (e.g., `crates/parser/src/lib.rs`
/// → `crates/parser/`), reads the `Cargo.toml` to extract `[package] name`,
/// and returns a deduplicated sorted list of package names.
///
/// Paths that don't match the `crates/<name>/...` pattern or whose crate
/// directory lacks a valid `Cargo.toml` are silently skipped.
fn map_files_to_packages(files: &[String], workspace_root: &Path) -> Vec<String> {
    let mut seen_dirs = std::collections::HashSet::new();
    let mut packages = Vec::new();

    for file in files {
        let parts: Vec<&str> = file.split('/').collect();
        // Match crates/<name>/... pattern (at least 3 segments)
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
///
/// Uses a minimal TOML parse to extract just the package name.
/// Returns `None` if the file cannot be read or lacks a `[package] name` field.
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

        // Files listed in reverse order of package name
        let files = vec![
            "crates/parser/src/lib.rs".to_string(),
            "crates/core/src/lib.rs".to_string(),
        ];
        let packages = map_files_to_packages(&files, workspace.path());
        assert_eq!(
            packages,
            vec!["filescope-core", "filescope-parser"],
            "packages should be sorted alphabetically"
        );
    }
}
