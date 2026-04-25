//! Integration tests for the plugin store read/write functions.
//!
//! These tests verify that `PluginSnapshot` values round-trip correctly through
//! postcard serialization and that the file-system helpers create directories
//! and handle missing files gracefully.

use soll_store::plugin_store::{
    deserialize_snapshot, read_snapshot, serialize_snapshot, write_snapshot, PluginEdge,
    PluginNode, PluginSnapshot, PLUGIN_STORE_SCHEMA_VERSION,
};
use soll_store::types::CachedAnnotation;
use tempfile::TempDir;

/// Verifies that writing and reading an empty snapshot round-trips correctly.
#[test]
fn round_trip_empty_snapshot() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    let snapshot = PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: vec![],
        edges: vec![],
    };

    write_snapshot(root, "test-plugin", &snapshot).unwrap();
    let loaded = read_snapshot(root, "test-plugin").unwrap();

    assert!(loaded.is_some(), "expected Some after writing snapshot");
    let loaded = loaded.unwrap();
    assert_eq!(loaded.schema_version, PLUGIN_STORE_SCHEMA_VERSION);
    assert_eq!(loaded.nodes.len(), 0);
    assert_eq!(loaded.edges.len(), 0);
}

/// Verifies that a snapshot with nodes (including annotations) and edges
/// round-trips correctly through postcard serialization.
#[test]
fn round_trip_with_nodes_and_edges() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    let snapshot = PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: vec![
            PluginNode {
                path: "src/pages/checkout.tsx".to_owned(),
                annotations: vec![
                    CachedAnnotation {
                        key: "test-suite".to_owned(),
                        value: vec![0x01, 0x02, 0x03],
                    },
                    CachedAnnotation {
                        key: "coverage".to_owned(),
                        value: vec![0xFF],
                    },
                ],
            },
            PluginNode {
                path: "src/lib/cart.ts".to_owned(),
                annotations: vec![],
            },
        ],
        edges: vec![
            PluginEdge {
                from: "src/pages/checkout.tsx".to_owned(),
                to: "src/lib/cart.ts".to_owned(),
            },
            PluginEdge {
                from: "src/lib/cart.ts".to_owned(),
                to: "src/lib/api.ts".to_owned(),
            },
        ],
    };

    write_snapshot(root, "browser-tests", &snapshot).unwrap();
    let loaded = read_snapshot(root, "browser-tests").unwrap().unwrap();

    assert_eq!(loaded.schema_version, snapshot.schema_version);
    assert_eq!(loaded.nodes.len(), 2);
    assert_eq!(loaded.nodes[0].path, "src/pages/checkout.tsx");
    assert_eq!(loaded.nodes[0].annotations.len(), 2);
    assert_eq!(loaded.nodes[0].annotations[0].key, "test-suite");
    assert_eq!(loaded.nodes[0].annotations[0].value, vec![0x01, 0x02, 0x03]);
    assert_eq!(loaded.nodes[1].path, "src/lib/cart.ts");
    assert_eq!(loaded.nodes[1].annotations.len(), 0);
    assert_eq!(loaded.edges.len(), 2);
    assert_eq!(loaded.edges[0].from, "src/pages/checkout.tsx");
    assert_eq!(loaded.edges[0].to, "src/lib/cart.ts");
    assert_eq!(loaded.edges[1].from, "src/lib/cart.ts");
    assert_eq!(loaded.edges[1].to, "src/lib/api.ts");
}

/// Verifies that `read_snapshot` returns `Ok(None)` when no snapshot file exists.
#[test]
fn read_returns_none_for_missing_file() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    let result = read_snapshot(root, "nonexistent-plugin").unwrap();
    assert!(result.is_none(), "expected None for missing snapshot file");
}

/// Verifies that `write_snapshot` creates all necessary parent directories
/// even when the plugin store directory does not yet exist.
#[test]
fn write_creates_directories() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    let snapshot = PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: vec![],
        edges: vec![],
    };

    // The plugin store directory does not exist yet — write must create it.
    write_snapshot(root, "new-plugin", &snapshot).unwrap();

    // Verify the file exists by reading it back.
    let loaded = read_snapshot(root, "new-plugin")
        .unwrap()
        .expect("snapshot should exist after write");
    assert_eq!(loaded.schema_version, PLUGIN_STORE_SCHEMA_VERSION);
}

/// Verifies that `read_snapshot` returns `Ok(None)` when the stored snapshot
/// has a schema version that does not match `PLUGIN_STORE_SCHEMA_VERSION`.
///
/// This exercises the silent cache-eviction path: after a format bump callers
/// get a clean slate instead of an error.
#[test]
fn read_returns_none_for_version_mismatch() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    // Write a snapshot with a deliberately wrong schema version.
    let stale = PluginSnapshot {
        schema_version: 999,
        nodes: vec![],
        edges: vec![],
    };
    write_snapshot(root, "versioned-plugin", &stale).unwrap();

    // Reading back must return None, not Some or an error.
    let result = read_snapshot(root, "versioned-plugin").unwrap();
    assert!(
        result.is_none(),
        "expected Ok(None) for schema version mismatch, got Some"
    );
}

/// Verifies that `serialize_snapshot` / `deserialize_snapshot` form a pure
/// round-trip independent of the filesystem.
#[test]
fn serialize_deserialize_round_trip() {
    let snapshot = PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: vec![PluginNode {
            path: "src/foo.ts".to_owned(),
            annotations: vec![],
        }],
        edges: vec![],
    };

    let bytes = serialize_snapshot(&snapshot).unwrap();
    let loaded = deserialize_snapshot(&bytes).unwrap().unwrap();

    assert_eq!(loaded.schema_version, snapshot.schema_version);
    assert_eq!(loaded.nodes.len(), 1);
    assert_eq!(loaded.nodes[0].path, "src/foo.ts");
}

/// Verifies that `deserialize_snapshot` returns `Ok(None)` for version mismatches
/// without touching the filesystem.
#[test]
fn deserialize_returns_none_for_version_mismatch() {
    let stale = PluginSnapshot {
        schema_version: 999,
        nodes: vec![],
        edges: vec![],
    };
    let bytes = serialize_snapshot(&stale).unwrap();
    let result = deserialize_snapshot(&bytes).unwrap();
    assert!(
        result.is_none(),
        "expected Ok(None) for schema version mismatch in deserialize_snapshot"
    );
}
