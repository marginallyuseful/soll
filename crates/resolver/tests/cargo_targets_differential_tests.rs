//! Compares `cargo_targets` with `cargo metadata --no-deps` for every package
//! of the soll workspace and of the workspaces listed in `SOLL_CARGO_TARGETS_REPOS`
//! (a `:`-separated list of directories with a `Cargo.toml`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use soll_core::vfs::OsFs;
use soll_resolver::cargo_targets::{cargo_targets, TargetKind};

type Row = (String, String, String);

fn kind_label(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Lib => "lib",
        TargetKind::Bin => "bin",
        TargetKind::Test => "test",
        TargetKind::Bench => "bench",
        TargetKind::Example => "example",
        TargetKind::BuildScript => "custom-build",
    }
}

fn metadata_label(kinds: &[String]) -> String {
    const LIB_KINDS: [&str; 6] = ["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];
    for primary in ["bin", "test", "bench", "example", "custom-build"] {
        if kinds.iter().any(|k| k == primary) {
            return primary.to_owned();
        }
    }
    if kinds.iter().any(|k| LIB_KINDS.contains(&k.as_str())) {
        return "lib".to_owned();
    }
    kinds.join(",")
}

struct Comparison {
    packages: usize,
    compared: usize,
    mismatches: Vec<String>,
}

fn compare_workspace(repo: &Path) -> Comparison {
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(repo.join("Cargo.toml"))
        .output()
        .expect("cargo must be runnable for the differential test");
    assert!(
        output.status.success(),
        "cargo metadata failed for {}: {}",
        repo.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    let mut result = Comparison {
        packages: 0,
        compared: 0,
        mismatches: Vec::new(),
    };
    for package in metadata["packages"].as_array().unwrap() {
        result.packages += 1;
        let package_name = package["name"].as_str().unwrap();
        let manifest = PathBuf::from(package["manifest_path"].as_str().unwrap());
        let package_dir = manifest.parent().unwrap();

        let expected: BTreeSet<Row> = package["targets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let kinds: Vec<String> = t["kind"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|k| k.as_str().unwrap().to_owned())
                    .collect();
                let src = PathBuf::from(t["src_path"].as_str().unwrap());
                let rel = src.strip_prefix(package_dir).unwrap_or(&src);
                (
                    metadata_label(&kinds),
                    t["name"].as_str().unwrap().to_owned(),
                    rel.to_string_lossy().into_owned(),
                )
            })
            .collect();
        let actual: BTreeSet<Row> = cargo_targets(package_dir, &OsFs)
            .into_iter()
            .map(|t| {
                let rel = t.root.strip_prefix(package_dir).unwrap_or(&t.root);
                (
                    kind_label(t.kind).to_owned(),
                    t.name,
                    rel.to_string_lossy().into_owned(),
                )
            })
            .collect();

        result.compared += expected.len();
        for row in expected.difference(&actual) {
            result.mismatches.push(format!(
                "{}: {package_name}: cargo lists {} `{}` at {}, function misses it",
                repo.display(),
                row.0,
                row.1,
                row.2
            ));
        }
        for row in actual.difference(&expected) {
            result.mismatches.push(format!(
                "{}: {package_name}: function lists {} `{}` at {}, cargo does not",
                repo.display(),
                row.0,
                row.1,
                row.2
            ));
        }
    }
    result
}

fn repos() -> Vec<PathBuf> {
    let soll_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf();
    let mut repos = vec![soll_root];
    if let Ok(extra) = std::env::var("SOLL_CARGO_TARGETS_REPOS") {
        repos.extend(
            extra
                .split(':')
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
        );
    }
    repos
}

#[test]
fn cargo_targets_match_cargo_metadata() {
    let mut mismatches = Vec::new();
    for repo in repos() {
        let result = compare_workspace(&repo);
        eprintln!(
            "{}: {} packages, {} cargo targets compared, {} mismatches",
            repo.display(),
            result.packages,
            result.compared,
            result.mismatches.len()
        );
        mismatches.extend(result.mismatches);
    }
    for mismatch in &mismatches {
        eprintln!("MISMATCH {mismatch}");
    }
    assert!(mismatches.is_empty(), "{} mismatches", mismatches.len());
}
