//! Integration tests for the lockfile parsing/hashing/diffing pipeline that
//! backs soll's manifest auto-detection (see `crates/lockfile/src/manifest.rs`
//! and `crates/cli/tests/f1_lockfile_deopt_tests.rs`).
//!
//! Tests use temporary fixtures to verify the full pipeline:
//! parse lockfiles → compute composite hashes → diff → affected set.

use std::collections::HashSet;
use std::path::Path;

use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::diff::diff_lockfiles;
use soll_lockfile::parser::{detect_format, parser_for_path};

/// Parses a lockfile at `path` using `content` and returns the composite hashes.
fn parse_and_hash(
    path: &Path,
    content: &str,
) -> std::collections::HashMap<String, soll_lockfile::types::PackageCompositeHash> {
    let parser = parser_for_path(path).expect("parser must be found");
    let lockfile = parser.parse(content).expect("parse must succeed");
    compute_composite_hashes(&lockfile)
}

#[test]
fn lockfile_cli_detect_format_for_known_filenames() {
    use soll_lockfile::types::LockfileFormat;

    assert_eq!(
        detect_format(Path::new("package-lock.json")),
        Some(LockfileFormat::Npm)
    );
    assert_eq!(
        detect_format(Path::new("pnpm-lock.yaml")),
        Some(LockfileFormat::Pnpm)
    );
    assert_eq!(
        detect_format(Path::new("yarn.lock")),
        Some(LockfileFormat::YarnClassic)
    );
    assert_eq!(
        detect_format(Path::new("bun.lock")),
        Some(LockfileFormat::Bun)
    );
}

#[test]
fn lockfile_cli_full_pipeline_npm_no_changes() {
    // When old and new lockfiles are identical, diff is empty.
    let content = r#"{
      "lockfileVersion": 2,
      "packages": {
        "node_modules/lodash": {
          "version": "4.17.21",
          "resolved": "https://registry.npmjs.org/lodash/-/lodash-4.17.21.tgz",
          "integrity": "sha512-v2kDEe=="
        }
      }
    }"#;
    let path = Path::new("package-lock.json");
    let old_hashes = parse_and_hash(path, content);
    let new_hashes = parse_and_hash(path, content);
    let changed = diff_lockfiles(&old_hashes, &new_hashes);
    assert!(
        changed.is_empty(),
        "identical lockfiles must have empty diff"
    );
}

#[test]
fn lockfile_cli_full_pipeline_npm_version_bump() {
    // A version bump in the new lockfile produces a diff entry.
    let old_content = r#"{
      "lockfileVersion": 2,
      "packages": {
        "node_modules/lodash": {
          "version": "4.17.20",
          "resolved": "https://registry.npmjs.org/lodash/-/lodash-4.17.20.tgz",
          "integrity": "sha512-old=="
        }
      }
    }"#;
    let new_content = r#"{
      "lockfileVersion": 2,
      "packages": {
        "node_modules/lodash": {
          "version": "4.17.21",
          "resolved": "https://registry.npmjs.org/lodash/-/lodash-4.17.21.tgz",
          "integrity": "sha512-new=="
        }
      }
    }"#;
    let path = Path::new("package-lock.json");
    let old_hashes = parse_and_hash(path, old_content);
    let new_hashes = parse_and_hash(path, new_content);
    let changed = diff_lockfiles(&old_hashes, &new_hashes);
    assert!(changed.contains("lodash"), "bumped lodash must be in diff");
}

#[test]
fn lockfile_cli_full_pipeline_pnpm_no_changes() {
    let content = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21:\n    resolution: {integrity: sha512-test==}\n";
    let path = Path::new("pnpm-lock.yaml");
    let old_hashes = parse_and_hash(path, content);
    let new_hashes = parse_and_hash(path, content);
    let changed = diff_lockfiles(&old_hashes, &new_hashes);
    assert!(changed.is_empty());
}

#[test]
fn lockfile_cli_full_pipeline_pnpm_package_added() {
    let old_content = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21:\n    resolution: {integrity: sha512-old==}\n";
    let new_content = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21:\n    resolution: {integrity: sha512-old==}\n  react@18.3.0:\n    resolution: {integrity: sha512-react==}\n";
    let path = Path::new("pnpm-lock.yaml");
    let old_hashes = parse_and_hash(path, old_content);
    let new_hashes = parse_and_hash(path, new_content);
    let changed = diff_lockfiles(&old_hashes, &new_hashes);
    assert!(changed.contains("react"), "added react must be in diff");
    assert!(
        !changed.contains("lodash"),
        "unchanged lodash must not be in diff"
    );
}

#[test]
fn lockfile_cli_changed_packages_feed_into_affected_set() {
    use soll_core::annotations::Annotations;
    use soll_core::ids::FileId;
    use soll_core::interner::{Interner, InternerExt};
    use soll_core::path::RootRelativePath;
    use soll_graph::affected::AffectedSet;
    use soll_graph::types::{ExternalNode, FileNode, ImportGraph};
    use soll_graph::SelectionTask;
    use std::path::PathBuf;

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let file_id = FileId::new(interner.intern_path(&PathBuf::from("src/app.ts")));
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new("src/app.ts"),
        annotations: Annotations::new(),
    });
    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    graph.add_file_to_external_edge(file_id, "lodash");

    let changed: HashSet<String> = ["lodash".to_string()].into_iter().collect();
    let affected = AffectedSet::compute_with_deps(&[], &changed, &graph, SelectionTask::default());
    assert!(
        affected.is_affected(file_id),
        "src/app.ts must be affected because lodash changed"
    );
}
