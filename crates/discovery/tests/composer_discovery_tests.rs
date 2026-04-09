//! Tests for [`ComposerWorkspaceDiscovery`].
//!
//! All tests use [`MemoryFs`] so no real filesystem access occurs.

use filescope_core::vfs::MemoryFs;
use filescope_core::workspace::WorkspaceDiscovery;
use filescope_discovery::ComposerWorkspaceDiscovery;
use std::path::Path;

/// No composer.json present — should return an empty topology (not an error).
#[test]
fn no_composer_json_returns_empty_topology() {
    let fs = MemoryFs::new();
    let discovery = ComposerWorkspaceDiscovery;

    let topology = discovery
        .discover(Path::new("/project"), &fs)
        .expect("discovery must not error");

    assert!(
        topology.is_empty(),
        "topology should be empty when no composer.json"
    );
}

/// composer.json with a name field — topology has one package with that name.
#[test]
fn composer_json_with_name_returns_single_package() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/project/composer.json",
        r#"{ "name": "personio/monolith" }"#,
    );

    let discovery = ComposerWorkspaceDiscovery;
    let topology = discovery
        .discover(Path::new("/project"), &fs)
        .expect("discovery must not error");

    assert_eq!(topology.len(), 1);
    let pkg = topology
        .find_by_name("personio/monolith")
        .expect("package not found");
    assert_eq!(pkg.name, "personio/monolith");
    assert_eq!(pkg.path.to_string_lossy(), ".");
}

/// composer.json without a name field — topology has one package with an empty name.
#[test]
fn composer_json_without_name_returns_empty_name() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/composer.json", r#"{}"#);

    let discovery = ComposerWorkspaceDiscovery;
    let topology = discovery
        .discover(Path::new("/project"), &fs)
        .expect("discovery must not error");

    assert_eq!(topology.len(), 1);
    let pkg = &topology.packages()[0];
    assert_eq!(pkg.name, "");
    assert_eq!(pkg.path.to_string_lossy(), ".");
}

/// Extra fields in composer.json — only the name is extracted.
#[test]
fn composer_json_with_extra_fields_extracts_only_name() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/project/composer.json",
        r#"{ "name": "foo/bar", "require": {}, "autoload": {} }"#,
    );

    let discovery = ComposerWorkspaceDiscovery;
    let topology = discovery
        .discover(Path::new("/project"), &fs)
        .expect("discovery must not error");

    assert_eq!(topology.len(), 1);
    let pkg = topology.find_by_name("foo/bar").expect("package not found");
    assert_eq!(pkg.name, "foo/bar");
}

/// Malformed JSON in composer.json — graceful failure, returns empty topology.
#[test]
fn malformed_composer_json_returns_empty_topology() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/composer.json", r#"{ this is not valid json "#);

    let discovery = ComposerWorkspaceDiscovery;
    let topology = discovery
        .discover(Path::new("/project"), &fs)
        .expect("discovery must not error");

    assert!(
        topology.is_empty(),
        "malformed JSON should yield empty topology"
    );
}
