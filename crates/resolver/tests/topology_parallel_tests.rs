//! Tests for parallel workspace topology discovery.
//!
//! Verifies that topology discovery with parallel package.json reads
//! produces identical results to the sequential implementation.

use std::path::{Path, PathBuf};

use filescope_core::vfs::MemoryFs;
use filescope_resolver::composite_discovery::discover_topology_with_files;

fn make_package_json(name: &str) -> String {
    format!(r#"{{"name": "{name}", "main": "src/index.ts"}}"#)
}

/// Multiple packages should all be discovered.
#[test]
fn discovers_all_packages_from_known_files() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    fs.add(
        &root.join("pnpm-workspace.yaml"),
        "packages:\n  - 'packages/*'",
    );
    fs.add(
        &root.join("packages/alpha/package.json"),
        &make_package_json("@scope/alpha"),
    );
    fs.add(
        &root.join("packages/beta/package.json"),
        &make_package_json("@scope/beta"),
    );
    fs.add(
        &root.join("packages/gamma/package.json"),
        &make_package_json("@scope/gamma"),
    );
    // Source entry points for probing
    fs.add(&root.join("packages/alpha/src/index.ts"), "");
    fs.add(&root.join("packages/beta/src/index.ts"), "");
    fs.add(&root.join("packages/gamma/src/index.ts"), "");

    let files: Vec<PathBuf> = vec![
        root.join("packages/alpha/package.json"),
        root.join("packages/beta/package.json"),
        root.join("packages/gamma/package.json"),
    ];

    let topology = discover_topology_with_files(root, &fs, Some(&files), None);
    let mut names: Vec<_> = topology.packages().iter().map(|p| p.name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["@scope/alpha", "@scope/beta", "@scope/gamma"]);
}

/// Packages without a name field should be skipped.
#[test]
fn skips_packages_without_name() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    fs.add(
        &root.join("pnpm-workspace.yaml"),
        "packages:\n  - 'packages/*'",
    );
    fs.add(
        &root.join("packages/named/package.json"),
        &make_package_json("@scope/named"),
    );
    fs.add(
        &root.join("packages/anonymous/package.json"),
        r#"{"version": "1.0.0"}"#,
    );
    fs.add(&root.join("packages/named/src/index.ts"), "");

    let files: Vec<PathBuf> = vec![
        root.join("packages/named/package.json"),
        root.join("packages/anonymous/package.json"),
    ];

    let topology = discover_topology_with_files(root, &fs, Some(&files), None);
    assert_eq!(topology.packages().len(), 1);
    assert_eq!(topology.packages()[0].name, "@scope/named");
}
