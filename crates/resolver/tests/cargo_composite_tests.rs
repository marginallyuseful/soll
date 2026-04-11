//! Tests that verify [`CargoWorkspaceDiscovery`] is wired into the composite
//! discovery chain, so Cargo projects are found automatically when no JS or
//! PHP workspace files are present.
//!
//! All tests use [`MemoryFs`] — no real filesystem I/O occurs.

use filescope_core::vfs::MemoryFs;
use filescope_core::WorkspaceDiscovery;
use filescope_resolver::composite_discovery::{discover_topology, CompositeWorkspaceDiscovery};
use std::path::Path;

// ── Single-crate Cargo project is discovered ──────────────────────────────────

/// Composite discovery must find a single-crate Cargo project (Cargo.toml with
/// [package]) when no package.json or composer.json is present.
#[test]
fn cargo_composite_single_crate_is_discovered() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/Cargo.toml",
        "[package]\nname = \"my-crate\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    fs.add_file("project/src/lib.rs", "// lib");

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();

    assert_eq!(
        topology.len(),
        1,
        "single-crate Cargo project must yield one package"
    );
    assert!(
        topology.find_by_name("my-crate").is_some(),
        "package 'my-crate' not found in topology"
    );
}

/// The discovered single-crate package must have its source entry populated
/// when src/lib.rs exists.
#[test]
fn cargo_composite_single_crate_source_entry_detected() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/Cargo.toml",
        "[package]\nname = \"my-lib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    fs.add_file("project/src/lib.rs", "// lib");

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();

    let pkg = topology
        .find_by_name("my-lib")
        .expect("package 'my-lib' not found");
    assert_eq!(
        pkg.source_entry.as_deref(),
        Some("src/lib.rs"),
        "source_entry should be src/lib.rs when the file exists"
    );
}

// ── Cargo workspace is discovered ─────────────────────────────────────────────

/// Composite discovery must find all members of a Cargo workspace (Cargo.toml
/// with [workspace]) when no JS or PHP workspace files are present.
#[test]
fn cargo_composite_workspace_members_are_discovered() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/Cargo.toml",
        "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n",
    );
    fs.add_file(
        "project/crates/alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    fs.add_file(
        "project/crates/beta/Cargo.toml",
        "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();

    assert_eq!(topology.len(), 2, "workspace must yield two packages");
    assert!(
        topology.find_by_name("alpha").is_some(),
        "'alpha' not found"
    );
    assert!(topology.find_by_name("beta").is_some(), "'beta' not found");
}

// ── JS strategies take priority over Cargo ────────────────────────────────────

/// When pnpm-workspace.yaml is present alongside Cargo.toml, the pnpm strategy
/// must win and Cargo packages must not appear in the topology.
#[test]
fn cargo_composite_pnpm_takes_priority_over_cargo() {
    let mut fs = MemoryFs::new();
    // JS workspace
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'packages/*'");
    fs.add_file(
        "project/packages/web/package.json",
        r#"{ "name": "@scope/web" }"#,
    );
    // Cargo workspace (should NOT be discovered)
    fs.add_file(
        "project/Cargo.toml",
        "[package]\nname = \"server\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();

    assert!(
        topology.find_by_name("@scope/web").is_some(),
        "pnpm package must be found"
    );
    assert!(
        topology.find_by_name("server").is_none(),
        "Cargo package must NOT appear when pnpm workspace takes priority"
    );
}

/// When package.json with workspaces is present alongside Cargo.toml, the
/// npm strategy must win and Cargo packages must not appear.
#[test]
fn cargo_composite_npm_takes_priority_over_cargo() {
    let mut fs = MemoryFs::new();
    // npm workspace
    fs.add_file(
        "project/package.json",
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
    );
    fs.add_file(
        "project/packages/ui/package.json",
        r#"{ "name": "@scope/ui" }"#,
    );
    // Cargo project (should NOT be discovered)
    fs.add_file(
        "project/Cargo.toml",
        "[package]\nname = \"server\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();

    assert!(
        topology.find_by_name("@scope/ui").is_some(),
        "npm package must be found"
    );
    assert!(
        topology.find_by_name("server").is_none(),
        "Cargo package must NOT appear when npm workspace takes priority"
    );
}

// ── Composer takes priority over Cargo ────────────────────────────────────────

/// When composer.json is present alongside Cargo.toml, Composer must win and
/// Cargo packages must not appear.
#[test]
fn cargo_composite_composer_takes_priority_over_cargo() {
    let mut fs = MemoryFs::new();
    // Composer workspace
    fs.add_file(
        "project/composer.json",
        r#"{"name":"my/project","repositories":[{"type":"path","url":"packages/phplib"}]}"#,
    );
    fs.add_file(
        "project/packages/phplib/composer.json",
        r#"{"name":"my/phplib"}"#,
    );
    // Cargo project (should NOT be discovered because Composer won first)
    fs.add_file(
        "project/Cargo.toml",
        "[package]\nname = \"server\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();

    // Composer topology found — Cargo package must not appear.
    assert!(
        topology.find_by_name("server").is_none(),
        "Cargo package must NOT appear when Composer workspace takes priority"
    );
}

// ── No Cargo.toml — falls through to empty ────────────────────────────────────

/// When there is no workspace file of any kind, composite discovery must return
/// an empty topology (not an error).
#[test]
fn cargo_composite_no_workspace_files_returns_empty() {
    let mut fs = MemoryFs::new();
    fs.add_dir("project");

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();

    assert!(
        topology.is_empty(),
        "topology must be empty when no workspace files exist"
    );
}

// ── discover_topology free function ──────────────────────────────────────────

/// Verifies that the `discover_topology` free function also finds a Cargo
/// single-crate project.
#[test]
fn cargo_composite_discover_topology_finds_cargo_project() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/Cargo.toml",
        "[package]\nname = \"standalone\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    fs.add_file("project/src/lib.rs", "// lib");

    let topology = discover_topology(Path::new("project"), &fs);

    assert_eq!(
        topology.len(),
        1,
        "free function must also discover Cargo projects"
    );
    assert!(topology.find_by_name("standalone").is_some());
}
