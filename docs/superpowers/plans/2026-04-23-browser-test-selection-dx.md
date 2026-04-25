# Browser Test Selection DX — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver end-to-end browser test selection for Playwright via a Vite bundler plugin + Playwright fixture mixin, with chunk nodes modeled in soll's import graph and test→chunk edge caching keyed by content hashes.

**Architecture:** Bundler plugins write chunk overlay files that get merged into soll's import graph as annotated `kind:chunk` nodes. The Playwright fixture reads test→chunk edges (a separate dual-hash-keyed cache), delegates selection to `soll affected`, records network URLs during test runs, and writes updated edges. Everything flows through the existing NAPI bindings with minimal new surface.

**Tech Stack:** Rust (soll-core, soll-graph, soll-store, soll-napi), TypeScript (Vite plugin API, Playwright fixture API), postcard serialization, bun:test

**Brief:** `docs/briefs/browser-test-selection-dx.md` (on branch `browser-test-selection-dx`)

**Scope:** This plan covers the foundation — Rust graph extensions + NAPI + `@soll/vite` + `@soll/playwright`. Additional bundler plugins (webpack, Next.js, esbuild) are a follow-up plan.

---

## File Structure

### Rust — new files

| File | Responsibility |
|------|---------------|
| `crates/store/src/chunk_overlay.rs` | Chunk overlay types + read/write (postcard serialization to `.soll/chunk-overlay`) |
| `crates/store/src/test_chunk_edges.rs` | Test→chunk edge store: append, load, compact, validity check |
| `crates/graph/src/chunk_merge.rs` | Merge chunk overlay into ImportGraph (add nodes + edges) |
| `crates/graph/tests/chunk_merge_tests.rs` | Tests for chunk merge + affected-set traversal through chunk nodes |
| `crates/graph/tests/chunk_affected_tests.rs` | Tests for affected-set selection via chunk→source reverse edges |
| `crates/store/tests/chunk_overlay_tests.rs` | Round-trip serialization tests |
| `crates/store/tests/test_chunk_edges_tests.rs` | Edge store append, load, compact, validity tests |
| `crates/napi/src/chunk_api.rs` | NAPI bindings for chunk overlay + test→chunk edges |
| `crates/napi/tests/chunk_api_tests.rs` | NAPI integration tests |

### Rust — modified files

| File | Change |
|------|--------|
| `crates/store/src/lib.rs` | Add `pub mod chunk_overlay; pub mod test_chunk_edges;` |
| `crates/graph/src/lib.rs` | Add `pub mod chunk_merge;` |
| `crates/napi/src/lib.rs` | Add `mod chunk_api;` and re-export NAPI methods |
| `crates/napi/src/graph_api.rs` | Add `merge_chunk_overlay` method on `SollInner` |
| `crates/cli/src/affected.rs` | Filter chunk nodes from default output, add `--include-chunks` |
| `crates/cli/src/main.rs` | Wire `--include-chunks` CLI flag |

### TypeScript — new packages

| File | Responsibility |
|------|---------------|
| `packages/vite/package.json` | Package manifest for `@marginallyuseful/soll-vite` |
| `packages/vite/tsconfig.json` | TypeScript config (extends base) |
| `packages/vite/build.mjs` | Build script (oxc-transform pattern) |
| `packages/vite/README.md` | Package docs |
| `packages/vite/src/index.ts` | Vite plugin: extract module graph → write chunk overlay |
| `packages/vite/src/path-utils.ts` | Git-root-relative path normalization |
| `packages/vite/src/__tests__/index.test.ts` | Plugin unit tests |
| `packages/vite/src/__tests__/path-utils.test.ts` | Path normalization tests |
| `packages/playwright/package.json` | Package manifest for `@marginallyuseful/soll-playwright` |
| `packages/playwright/tsconfig.json` | TypeScript config (extends base) |
| `packages/playwright/build.mjs` | Build script |
| `packages/playwright/README.md` | Package docs |
| `packages/playwright/src/index.ts` | Fixture mixin + convenience test/expect exports |
| `packages/playwright/src/fixture.ts` | Core fixture logic: selection, recording, edge writing |
| `packages/playwright/src/url-filter.ts` | In-scope origin resolution + HMR URL filtering |
| `packages/playwright/src/types.ts` | Config types, edge annotation types |
| `packages/playwright/src/__tests__/fixture.test.ts` | Selection logic unit tests |
| `packages/playwright/src/__tests__/url-filter.test.ts` | URL filtering tests |

---

## Task 1: Chunk Overlay Data Types and Persistence

**Files:**
- Create: `crates/store/src/chunk_overlay.rs`
- Create: `crates/store/tests/chunk_overlay_tests.rs`
- Modify: `crates/store/src/lib.rs`

The chunk overlay is a serialized file containing chunk node definitions (path, content hash, source files). Written by bundler plugins, read by the graph merger.

- [ ] **Step 1: Write the failing test for ChunkOverlay round-trip**

```rust
// crates/store/tests/chunk_overlay_tests.rs
use soll_store::chunk_overlay::{ChunkEntry, ChunkOverlay, read_overlay, write_overlay};
use std::io::Cursor;

#[test]
fn round_trip_empty_overlay() {
    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![],
    };
    let mut buf = Vec::new();
    write_overlay(&mut buf, &overlay).unwrap();
    let loaded = read_overlay(&mut Cursor::new(&buf)).unwrap();
    assert_eq!(loaded.chunks.len(), 0);
    assert_eq!(loaded.schema_version, 1);
}

#[test]
fn round_trip_with_chunks() {
    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![
            ChunkEntry {
                chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
                content_hash: [0xaa; 8],
                source_files: vec![
                    "src/pages/checkout.tsx".to_owned(),
                    "src/lib/cart.ts".to_owned(),
                ],
            },
            ChunkEntry {
                chunk_path: "dist/assets/vendor-c3d4.js".to_owned(),
                content_hash: [0xbb; 8],
                source_files: vec!["node_modules/react/index.js".to_owned()],
            },
        ],
    };
    let mut buf = Vec::new();
    write_overlay(&mut buf, &overlay).unwrap();
    let loaded = read_overlay(&mut Cursor::new(&buf)).unwrap();
    assert_eq!(loaded.chunks.len(), 2);
    assert_eq!(loaded.chunks[0].chunk_path, "dist/assets/checkout-a1b2.js");
    assert_eq!(loaded.chunks[0].content_hash, [0xaa; 8]);
    assert_eq!(loaded.chunks[0].source_files.len(), 2);
    assert_eq!(loaded.chunks[1].chunk_path, "dist/assets/vendor-c3d4.js");
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo xtask verify --filter chunk_overlay`
Expected: Compilation error — `chunk_overlay` module does not exist.

- [ ] **Step 3: Implement chunk overlay types and serialization**

```rust
// crates/store/src/chunk_overlay.rs

//! Chunk overlay: serialized chunk-to-source mappings written by bundler plugins.
//!
//! The overlay is a postcard-serialized file containing all build output chunks
//! and their source files. Bundler plugins write this after each build. The graph
//! merger reads it and adds chunk nodes + edges to the import graph.

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

/// A single build output chunk and the source files compiled into it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChunkEntry {
    /// Git-root-relative path to the output chunk (e.g., `dist/assets/checkout-a1b2.js`).
    pub chunk_path: String,
    /// 8-byte content hash of the chunk file (xxHash64).
    pub content_hash: [u8; 8],
    /// Git-root-relative paths to all source files in this chunk.
    pub source_files: Vec<String>,
}

/// The full chunk overlay written by a bundler plugin after each build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChunkOverlay {
    /// Schema version for forward compatibility.
    pub schema_version: u32,
    /// All chunks in the build output.
    pub chunks: Vec<ChunkEntry>,
}

/// Writes a chunk overlay to the given writer as postcard bytes.
pub fn write_overlay(writer: &mut dyn Write, overlay: &ChunkOverlay) -> std::io::Result<()> {
    let bytes =
        postcard::to_allocvec(overlay).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    writer.write_all(&bytes)
}

/// Reads a chunk overlay from the given reader.
pub fn read_overlay(reader: &mut dyn Read) -> std::io::Result<ChunkOverlay> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    postcard::from_bytes(&bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
}
```

- [ ] **Step 4: Wire module into crate**

Add to `crates/store/src/lib.rs`:
```rust
pub mod chunk_overlay;
```

- [ ] **Step 5: Run test to verify it passes**

Run: `cargo xtask verify --filter chunk_overlay`
Expected: PASS — both round-trip tests green.

- [ ] **Step 6: Commit**

```bash
git add crates/store/src/chunk_overlay.rs crates/store/src/lib.rs crates/store/tests/chunk_overlay_tests.rs
git commit -m "feat(store): add chunk overlay types and serialization"
```

---

## Task 2: Merge Chunk Overlay into Import Graph

**Files:**
- Create: `crates/graph/src/chunk_merge.rs`
- Create: `crates/graph/tests/chunk_merge_tests.rs`
- Modify: `crates/graph/src/lib.rs`

Chunk overlay entries become FileNodes (annotated `kind:chunk`) with edges to source files. This module handles the merge, including clearing existing chunk nodes on rebuild.

- [ ] **Step 1: Write the failing test for chunk merge**

```rust
// crates/graph/tests/chunk_merge_tests.rs
use soll_core::interner::Interner;
use soll_graph::chunk_merge::merge_chunk_overlay;
use soll_graph::types::ImportGraph;
use soll_store::chunk_overlay::{ChunkEntry, ChunkOverlay};

#[test]
fn merge_adds_chunk_nodes_and_edges() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    // Add a source file node that the chunk will reference.
    let src_id = interner.intern("src/cart.ts");
    graph.add_node(soll_graph::types::FileNode {
        file_id: soll_core::FileId::new(src_id),
        path: soll_core::path::RootRelativePath::new("src/cart.ts"),
        annotations: Default::default(),
    });

    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![ChunkEntry {
            chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
            content_hash: [0xaa; 8],
            source_files: vec!["src/cart.ts".to_owned()],
        }],
    };

    merge_chunk_overlay(&mut graph, &mut interner, &overlay);

    // Chunk node exists with kind annotation.
    let chunk_id = interner.lookup("dist/assets/checkout-a1b2.js").unwrap();
    let chunk_node = graph.node(soll_core::FileId::new(chunk_id)).unwrap();
    let kind: String = chunk_node.annotations.get("kind").unwrap();
    assert_eq!(kind, "chunk");

    // Content hash stored.
    let hash: [u8; 8] = chunk_node.annotations.get("content_hash").unwrap();
    assert_eq!(hash, [0xaa; 8]);

    // Edge from chunk → source file exists.
    let chunk_fid = soll_core::FileId::new(chunk_id);
    let edges: Vec<_> = graph.imports(chunk_fid).collect();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].to, soll_core::FileId::new(src_id));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo xtask verify --filter merge_adds_chunk`
Expected: Compilation error — `chunk_merge` module does not exist.

- [ ] **Step 3: Implement chunk merge**

```rust
// crates/graph/src/chunk_merge.rs

//! Merges a chunk overlay into the import graph.
//!
//! Chunk overlay entries become `FileNode`s annotated with `kind: "chunk"` and
//! `content_hash: [u8; 8]`. Edges are added from each chunk node to its source
//! files. Existing chunk nodes are cleared before merge (full replacement).

use soll_core::annotations::Annotations;
use soll_core::interner::Interner;
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_store::chunk_overlay::ChunkOverlay;

use crate::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

/// Annotation key marking a node as a chunk.
pub const CHUNK_KIND_KEY: &str = "kind";
/// Annotation value for chunk nodes.
pub const CHUNK_KIND_VALUE: &str = "chunk";
/// Annotation key for the chunk's content hash.
pub const CHUNK_CONTENT_HASH_KEY: &str = "content_hash";

/// Clears all existing chunk nodes and their edges from the graph,
/// then adds chunk nodes and edges from the overlay.
pub fn merge_chunk_overlay(
    graph: &mut ImportGraph,
    interner: &mut Interner,
    overlay: &ChunkOverlay,
) {
    // Phase 1: Identify and remove existing chunk nodes.
    let chunk_ids: Vec<FileId> = graph
        .nodes()
        .filter(|n| n.annotations.get::<String>(CHUNK_KIND_KEY).as_deref() == Some(CHUNK_KIND_VALUE))
        .map(|n| n.file_id)
        .collect();

    for id in &chunk_ids {
        graph.remove_node(*id);
    }

    // Phase 2: Add new chunk nodes + edges.
    for entry in &overlay.chunks {
        let chunk_sym = interner.intern(&entry.chunk_path);
        let chunk_fid = FileId::new(chunk_sym);

        let mut annotations = Annotations::new();
        annotations.set(CHUNK_KIND_KEY, &CHUNK_KIND_VALUE.to_owned());
        annotations.set(CHUNK_CONTENT_HASH_KEY, &entry.content_hash);

        graph.add_node(FileNode {
            file_id: chunk_fid,
            path: RootRelativePath::new(&entry.chunk_path),
            annotations,
        });

        // Add edges from chunk → each source file.
        for source_path in &entry.source_files {
            if let Some(source_sym) = interner.lookup(source_path) {
                let source_fid = FileId::new(source_sym);
                graph.add_edge(FileEdge {
                    from: chunk_fid,
                    to: source_fid,
                    kind: EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                });
            }
            // Source files not in the graph are silently skipped — they may be
            // node_modules paths or files outside the workspace.
        }
    }
}
```

- [ ] **Step 4: Add `remove_node` to ImportGraph**

The `ImportGraph` type currently has no `remove_node` method. Add one to `crates/graph/src/types.rs`:

```rust
/// Removes a file node and all its edges from the graph.
///
/// Removes the node entry and any edges where this node is the source or target.
/// Edge arena entries are not reclaimed (they become unreachable via adjacency lists).
pub fn remove_node(&mut self, id: FileId) {
    self.nodes.remove(&id);
    // Remove forward edges originating from this node.
    self.imports.remove(&id);
    // Remove reverse edge entries pointing to this node.
    self.imported_by.remove(&id);
    // Clean references to this node from other nodes' adjacency lists.
    // Forward: remove edges where edge.to == id from all imports lists.
    for indices in self.imports.values_mut() {
        indices.retain(|&idx| self.edges[idx as usize].to != id);
    }
    // Reverse: remove edges where edge.from == id from all imported_by lists.
    for indices in self.imported_by.values_mut() {
        indices.retain(|&idx| self.edges[idx as usize].from != id);
    }
}
```

- [ ] **Step 5: Wire module into crate**

Add to `crates/graph/src/lib.rs`:
```rust
pub mod chunk_merge;
```

- [ ] **Step 6: Run test to verify it passes**

Run: `cargo xtask verify --filter merge_adds_chunk`
Expected: PASS.

- [ ] **Step 7: Write test for affected-set traversal through chunk nodes**

```rust
// crates/graph/tests/chunk_affected_tests.rs
use soll_core::interner::Interner;
use soll_core::FileId;
use soll_graph::chunk_merge::merge_chunk_overlay;
use soll_graph::affected::AffectedSet;
use soll_graph::types::{FileEdge, FileNode, ImportGraph, EdgeKind};
use soll_store::chunk_overlay::{ChunkEntry, ChunkOverlay};

#[test]
fn affected_traverses_through_chunk_to_source() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    // Source file.
    let cart_sym = interner.intern("src/cart.ts");
    let cart_fid = FileId::new(cart_sym);
    graph.add_node(FileNode {
        file_id: cart_fid,
        path: soll_core::path::RootRelativePath::new("src/cart.ts"),
        annotations: Default::default(),
    });

    // Test file (imports page object, not the chunk — chunk edge is separate).
    let test_sym = interner.intern("e2e/checkout.spec.ts");
    let test_fid = FileId::new(test_sym);
    graph.add_node(FileNode {
        file_id: test_fid,
        path: soll_core::path::RootRelativePath::new("e2e/checkout.spec.ts"),
        annotations: Default::default(),
    });

    // Merge chunk overlay: chunk imports src/cart.ts.
    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![ChunkEntry {
            chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
            content_hash: [0xaa; 8],
            source_files: vec!["src/cart.ts".to_owned()],
        }],
    };
    merge_chunk_overlay(&mut graph, &mut interner, &overlay);

    // Add test→chunk edge (simulates what the fixture would do).
    let chunk_sym = interner.lookup("dist/assets/checkout-a1b2.js").unwrap();
    let chunk_fid = FileId::new(chunk_sym);
    graph.add_edge(FileEdge {
        from: test_fid,
        to: chunk_fid,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
    });

    // Affected set from changed src/cart.ts should include the test.
    let affected = AffectedSet::compute(&[cart_fid], &graph);
    assert!(affected.is_affected(test_fid), "test should be affected via chunk");
    assert!(affected.is_affected(chunk_fid), "chunk should be affected");
}

#[test]
fn unrelated_change_does_not_affect_test_via_chunk() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let cart_sym = interner.intern("src/cart.ts");
    let cart_fid = FileId::new(cart_sym);
    graph.add_node(FileNode {
        file_id: cart_fid,
        path: soll_core::path::RootRelativePath::new("src/cart.ts"),
        annotations: Default::default(),
    });

    let unrelated_sym = interner.intern("src/unrelated.ts");
    let unrelated_fid = FileId::new(unrelated_sym);
    graph.add_node(FileNode {
        file_id: unrelated_fid,
        path: soll_core::path::RootRelativePath::new("src/unrelated.ts"),
        annotations: Default::default(),
    });

    let test_sym = interner.intern("e2e/checkout.spec.ts");
    let test_fid = FileId::new(test_sym);
    graph.add_node(FileNode {
        file_id: test_fid,
        path: soll_core::path::RootRelativePath::new("e2e/checkout.spec.ts"),
        annotations: Default::default(),
    });

    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![ChunkEntry {
            chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
            content_hash: [0xaa; 8],
            source_files: vec!["src/cart.ts".to_owned()],
        }],
    };
    merge_chunk_overlay(&mut graph, &mut interner, &overlay);

    let chunk_sym = interner.lookup("dist/assets/checkout-a1b2.js").unwrap();
    let chunk_fid = FileId::new(chunk_sym);
    graph.add_edge(FileEdge {
        from: test_fid,
        to: chunk_fid,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
    });

    // Change unrelated file — test should NOT be affected.
    let affected = AffectedSet::compute(&[unrelated_fid], &graph);
    assert!(!affected.is_affected(test_fid));
}
```

- [ ] **Step 8: Run tests to verify they pass**

Run: `cargo xtask verify --filter chunk_affected`
Expected: PASS — affected set traverses through chunk nodes correctly.

- [ ] **Step 9: Commit**

```bash
git add crates/graph/src/chunk_merge.rs crates/graph/src/lib.rs crates/graph/src/types.rs crates/graph/tests/chunk_merge_tests.rs crates/graph/tests/chunk_affected_tests.rs
git commit -m "feat(graph): add chunk node merge and affected-set traversal"
```

---

## Task 3: Test→Chunk Edge Store

**Files:**
- Create: `crates/store/src/test_chunk_edges.rs`
- Create: `crates/store/tests/test_chunk_edges_tests.rs`
- Modify: `crates/store/src/lib.rs`

Concurrent-safe append-only store for test→chunk relationships, keyed by both test content hash and chunk content hash.

- [ ] **Step 1: Write the failing tests**

```rust
// crates/store/tests/test_chunk_edges_tests.rs
use soll_store::test_chunk_edges::{TestChunkEdge, EdgeStore};

#[test]
fn append_and_load_single_edge() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("edges");

    let edge = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xaa; 8],
        source_files: vec!["src/cart.ts".to_owned(), "src/checkout.tsx".to_owned()],
        recorded_urls: vec!["/assets/checkout-a1b2.js".to_owned()],
    };

    EdgeStore::append(&store_path, &edge).unwrap();
    let edges = EdgeStore::load(&store_path).unwrap();

    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].test_path, "e2e/checkout.spec.ts::chromium");
    assert_eq!(edges[0].source_files.len(), 2);
}

#[test]
fn load_deduplicates_last_write_wins() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("edges");

    let edge1 = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xaa; 8],
        source_files: vec!["src/cart.ts".to_owned()],
        recorded_urls: vec!["/assets/checkout-a1b2.js".to_owned()],
    };
    let edge2 = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xbb; 8], // different chunk hash
        source_files: vec!["src/cart.ts".to_owned(), "src/new.ts".to_owned()],
        recorded_urls: vec!["/assets/checkout-c3d4.js".to_owned()],
    };

    EdgeStore::append(&store_path, &edge1).unwrap();
    EdgeStore::append(&store_path, &edge2).unwrap();
    let edges = EdgeStore::load(&store_path).unwrap();

    // Last write wins for same (test_path, chunk_path) key.
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].chunk_content_hash, [0xbb; 8]);
    assert_eq!(edges[0].source_files.len(), 2);
}

#[test]
fn compact_prunes_deleted_tests() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("edges");

    let edge1 = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xaa; 8],
        source_files: vec!["src/cart.ts".to_owned()],
        recorded_urls: vec![],
    };
    let edge2 = TestChunkEdge {
        test_path: "e2e/deleted.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/vendor.js".to_owned(),
        test_content_hash: [0x22; 8],
        chunk_content_hash: [0xbb; 8],
        source_files: vec!["src/vendor.ts".to_owned()],
        recorded_urls: vec![],
    };

    EdgeStore::append(&store_path, &edge1).unwrap();
    EdgeStore::append(&store_path, &edge2).unwrap();

    // Only checkout test still exists.
    let current_tests: Vec<String> = vec!["e2e/checkout.spec.ts::chromium".to_owned()];
    EdgeStore::compact(&store_path, &current_tests).unwrap();

    let edges = EdgeStore::load(&store_path).unwrap();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].test_path, "e2e/checkout.spec.ts::chromium");
}

#[test]
fn load_returns_empty_for_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("nonexistent");
    let edges = EdgeStore::load(&store_path).unwrap();
    assert!(edges.is_empty());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo xtask verify --filter test_chunk_edges`
Expected: Compilation error — module does not exist.

- [ ] **Step 3: Implement edge store**

```rust
// crates/store/src/test_chunk_edges.rs

//! Test→chunk edge store: concurrent-safe append-only persistence.
//!
//! Each edge records a test→chunk relationship with dual content hash keying.
//! The store is a length-prefixed postcard file. Multiple processes can append
//! concurrently (O_APPEND atomicity for writes < PIPE_BUF). Loading deduplicates
//! (last-write-wins per `(test_path, chunk_path)` key). Compaction rewrites
//! the file with only the latest entries and prunes deleted tests.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::path::Path;

/// A single test→chunk edge with content hashes for cache validity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestChunkEdge {
    /// Composite key: `${testPath}::${project}`.
    pub test_path: String,
    /// Git-root-relative chunk path.
    pub chunk_path: String,
    /// Content hash of the test file at recording time.
    pub test_content_hash: [u8; 8],
    /// Content hash of the chunk file at recording time.
    pub chunk_content_hash: [u8; 8],
    /// Resolved source files for conservative fallback on stale edges.
    pub source_files: Vec<String>,
    /// Origin-stripped URLs recorded during the test.
    pub recorded_urls: Vec<String>,
}

/// Operations on the test→chunk edge store file.
pub struct EdgeStore;

impl EdgeStore {
    /// Appends a single edge to the store file. Concurrent-safe via O_APPEND.
    pub fn append(store_path: &Path, edge: &TestChunkEdge) -> std::io::Result<()> {
        let bytes = postcard::to_allocvec(edge)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let len = (bytes.len() as u32).to_le_bytes();

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(store_path)?;
        // Single write call for atomicity (len prefix + payload < PIPE_BUF).
        let mut record = Vec::with_capacity(4 + bytes.len());
        record.extend_from_slice(&len);
        record.extend_from_slice(&bytes);
        file.write_all(&record)
    }

    /// Loads all edges, deduplicated (last-write-wins per key pair).
    pub fn load(store_path: &Path) -> std::io::Result<Vec<TestChunkEdge>> {
        if !store_path.exists() {
            return Ok(Vec::new());
        }
        let file = File::open(store_path)?;
        let mut reader = BufReader::new(file);
        let mut edges: HashMap<(String, String), TestChunkEdge> = HashMap::new();

        loop {
            let mut len_buf = [0u8; 4];
            match reader.read_exact(&mut len_buf) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e),
            }
            let len = u32::from_le_bytes(len_buf) as usize;
            let mut payload = vec![0u8; len];
            reader.read_exact(&mut payload)?;
            if let Ok(edge) = postcard::from_bytes::<TestChunkEdge>(&payload) {
                let key = (edge.test_path.clone(), edge.chunk_path.clone());
                edges.insert(key, edge);
            }
            // Silently skip corrupt records.
        }

        Ok(edges.into_values().collect())
    }

    /// Compacts the store: deduplicates and prunes edges for deleted tests.
    pub fn compact(store_path: &Path, current_test_keys: &[String]) -> std::io::Result<()> {
        let edges = Self::load(store_path)?;
        let current: std::collections::HashSet<&str> =
            current_test_keys.iter().map(|s| s.as_str()).collect();

        // Rewrite the file with only current, deduplicated edges.
        let file = File::create(store_path)?;
        let mut writer = std::io::BufWriter::new(file);

        for edge in edges {
            if current.contains(edge.test_path.as_str()) {
                let bytes = postcard::to_allocvec(&edge)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
                let len = (bytes.len() as u32).to_le_bytes();
                writer.write_all(&len)?;
                writer.write_all(&bytes)?;
            }
        }
        writer.flush()
    }
}
```

- [ ] **Step 4: Wire module into crate**

Add to `crates/store/src/lib.rs`:
```rust
pub mod test_chunk_edges;
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo xtask verify --filter test_chunk_edges`
Expected: PASS — all 4 tests green.

- [ ] **Step 6: Commit**

```bash
git add crates/store/src/test_chunk_edges.rs crates/store/src/lib.rs crates/store/tests/test_chunk_edges_tests.rs
git commit -m "feat(store): add test-to-chunk edge store with concurrent-safe append"
```

---

## Task 4: NAPI Bindings for Chunk Overlay and Edge Store

**Files:**
- Create: `crates/napi/src/chunk_api.rs`
- Create: `crates/napi/tests/chunk_api_tests.rs`
- Modify: `crates/napi/src/lib.rs`
- Modify: `crates/napi/src/graph_api.rs`

Expose chunk overlay write/merge and test→chunk edge store operations to JavaScript.

- [ ] **Step 1: Write the failing test for NAPI chunk overlay merge**

```rust
// crates/napi/tests/chunk_api_tests.rs
use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};
use soll_store::chunk_overlay::{ChunkEntry, ChunkOverlay, write_overlay};
use std::io::Cursor;

#[test]
fn merge_overlay_adds_chunk_nodes_to_graph() {
    let dir = tempfile::tempdir().unwrap();
    let mut vfs = MemoryFs::new();
    vfs.add("src/cart.ts", b"export const cart = {};");

    let (mut inner, _result) = SollInner::build(
        BuildGraphInput {
            root: "/repo".to_owned(),
            files: vec!["src/cart.ts".to_owned()],
            base_ref: None,
            config: None,
        },
        &vfs,
    );

    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![ChunkEntry {
            chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
            content_hash: [0xaa; 8],
            source_files: vec!["src/cart.ts".to_owned()],
        }],
    };

    // Write overlay to temp file and merge.
    let overlay_path = dir.path().join("chunk-overlay");
    let mut file = std::fs::File::create(&overlay_path).unwrap();
    soll_store::chunk_overlay::write_overlay(&mut file, &overlay).unwrap();
    inner.merge_chunk_overlay(overlay_path.to_str().unwrap()).unwrap();

    // Verify chunk node appears in affected set when src/cart.ts changes.
    let affected = inner.get_affected_files(&["src/cart.ts".to_owned()]);
    let paths: Vec<&str> = affected.affected_files.iter().map(|f| f.path.as_str()).collect();
    assert!(paths.contains(&"dist/assets/checkout-a1b2.js"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo xtask verify --filter merge_overlay_adds`
Expected: Compilation error — `merge_chunk_overlay` method does not exist on `SollInner`.

- [ ] **Step 3: Add `merge_chunk_overlay` to SollInner**

In `crates/napi/src/graph_api.rs`, add method to `impl SollInner`:

```rust
/// Merges a chunk overlay from disk into the current graph.
///
/// Clears any existing chunk nodes, then adds new chunk nodes and edges
/// from the overlay. After this call, `get_affected_files` will traverse
/// through chunk nodes.
pub fn merge_chunk_overlay(&mut self, overlay_path: &str) -> Result<(), String> {
    let path = std::path::PathBuf::from(overlay_path);
    let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let overlay = soll_store::chunk_overlay::read_overlay(&mut file).map_err(|e| e.to_string())?;
    soll_graph::chunk_merge::merge_chunk_overlay(
        &mut self.result.graph,
        &mut self.result.interner,
        &overlay,
    );
    Ok(())
}
```

- [ ] **Step 4: Create NAPI-exported functions**

```rust
// crates/napi/src/chunk_api.rs

//! NAPI exports for chunk overlay and test→chunk edge store operations.
//!
//! These functions are tool-agnostic — they expose graph primitives,
//! not Playwright-specific knowledge.

use std::path::PathBuf;

/// Writes a chunk overlay file from JavaScript-provided data.
///
/// Called by bundler plugins after each build. The overlay file is read
/// by `mergeChunkOverlay` on the Soll instance during test initialization.
#[cfg(not(test))]
#[napi]
pub fn write_chunk_overlay(
    store_path: String,
    chunks: Vec<JsChunkEntry>,
) -> napi::Result<()> {
    let overlay = soll_store::chunk_overlay::ChunkOverlay {
        schema_version: 1,
        chunks: chunks.into_iter().map(|c| soll_store::chunk_overlay::ChunkEntry {
            chunk_path: c.chunk_path,
            content_hash: hash_bytes(&c.content_hash),
            source_files: c.source_files,
        }).collect(),
    };
    let path = PathBuf::from(&store_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| napi::Error::from_reason(e.to_string()))?;
    }
    let mut file = std::fs::File::create(&path).map_err(|e| napi::Error::from_reason(e.to_string()))?;
    soll_store::chunk_overlay::write_overlay(&mut file, &overlay)
        .map_err(|e| napi::Error::from_reason(e.to_string()))
}

/// Appends a test→chunk edge to the edge store.
///
/// Called by the Playwright fixture after a test runs to record
/// which chunks the test loaded.
#[cfg(not(test))]
#[napi]
pub fn append_test_chunk_edge(
    store_path: String,
    edge: JsTestChunkEdge,
) -> napi::Result<()> {
    let rust_edge = soll_store::test_chunk_edges::TestChunkEdge {
        test_path: edge.test_path,
        chunk_path: edge.chunk_path,
        test_content_hash: hash_bytes(&edge.test_content_hash),
        chunk_content_hash: hash_bytes(&edge.chunk_content_hash),
        source_files: edge.source_files,
        recorded_urls: edge.recorded_urls,
    };
    soll_store::test_chunk_edges::EdgeStore::append(&PathBuf::from(store_path), &rust_edge)
        .map_err(|e| napi::Error::from_reason(e.to_string()))
}

/// Loads all test→chunk edges, deduplicated (last-write-wins).
#[cfg(not(test))]
#[napi]
pub fn load_test_chunk_edges(store_path: String) -> napi::Result<Vec<JsTestChunkEdge>> {
    let edges = soll_store::test_chunk_edges::EdgeStore::load(&PathBuf::from(store_path))
        .map_err(|e| napi::Error::from_reason(e.to_string()))?;
    Ok(edges.into_iter().map(|e| JsTestChunkEdge {
        test_path: e.test_path,
        chunk_path: e.chunk_path,
        test_content_hash: e.test_content_hash.to_vec(),
        chunk_content_hash: e.chunk_content_hash.to_vec(),
        source_files: e.source_files,
        recorded_urls: e.recorded_urls,
    }).collect())
}

/// Compacts the edge store: deduplicates and prunes deleted tests.
#[cfg(not(test))]
#[napi]
pub fn compact_test_chunk_edges(
    store_path: String,
    current_test_keys: Vec<String>,
) -> napi::Result<()> {
    soll_store::test_chunk_edges::EdgeStore::compact(
        &PathBuf::from(store_path),
        &current_test_keys,
    ).map_err(|e| napi::Error::from_reason(e.to_string()))
}

// --- JS types ---

#[cfg_attr(not(test), napi(object))]
#[derive(Debug, Clone)]
pub struct JsChunkEntry {
    pub chunk_path: String,
    pub content_hash: Vec<u8>,
    pub source_files: Vec<String>,
}

#[cfg_attr(not(test), napi(object))]
#[derive(Debug, Clone)]
pub struct JsTestChunkEdge {
    pub test_path: String,
    pub chunk_path: String,
    pub test_content_hash: Vec<u8>,
    pub chunk_content_hash: Vec<u8>,
    pub source_files: Vec<String>,
    pub recorded_urls: Vec<String>,
}

fn hash_bytes(bytes: &[u8]) -> [u8; 8] {
    let mut arr = [0u8; 8];
    let len = bytes.len().min(8);
    arr[..len].copy_from_slice(&bytes[..len]);
    arr
}
```

- [ ] **Step 5: Wire module into napi crate**

Add to `crates/napi/src/lib.rs`:
```rust
mod chunk_api;
```

Add `soll-store` to `crates/napi/Cargo.toml` dependencies if not already present.

- [ ] **Step 6: Run tests**

Run: `cargo xtask verify --filter chunk_api`
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add crates/napi/src/chunk_api.rs crates/napi/src/graph_api.rs crates/napi/src/lib.rs crates/napi/tests/chunk_api_tests.rs crates/napi/Cargo.toml
git commit -m "feat(napi): add chunk overlay and test-chunk edge bindings"
```

---

## Task 5: CLI Filtering for Chunk Nodes

**Files:**
- Modify: `crates/cli/src/affected.rs`
- Modify: `crates/cli/src/main.rs`

Exclude chunk-annotated nodes from default `soll affected` output. Add `--include-chunks` flag.

- [ ] **Step 1: Write the test**

Add a test in `crates/cli/tests/` or verify via integration test that `soll affected` output excludes chunk nodes by default. Since CLI tests depend on the full binary, this is best verified as a manual integration step after the changes.

For now, write a unit test for the filtering logic:

```rust
// In crates/cli/src/affected.rs — add test module at bottom
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_chunk_node_detects_kind_annotation() {
        assert!(is_chunk_node(&[("kind".to_owned(), serde_json::json!("chunk"))]));
        assert!(!is_chunk_node(&[("barrel".to_owned(), serde_json::json!(true))]));
        assert!(!is_chunk_node(&[]));
    }
}
```

- [ ] **Step 2: Add filtering logic to `affected.rs`**

In `crates/cli/src/affected.rs`, add a filter function and apply it to the output:

```rust
/// Returns true if the annotation set indicates a chunk node.
fn is_chunk_node(annotations: &[(String, serde_json::Value)]) -> bool {
    annotations.iter().any(|(k, v)| k == "kind" && v == "chunk")
}
```

In the function that builds `AffectedData`, filter out chunk nodes unless `--include-chunks` is set:

```rust
// Before returning affected files, filter chunks unless opted in.
if !options.include_chunks {
    data.files.retain(|f| !is_chunk_node(&f.annotations_as_pairs()));
}
```

- [ ] **Step 3: Add `--include-chunks` CLI flag**

In `crates/cli/src/main.rs`, add the flag to the affected subcommand's CLI args:

```rust
/// Include build output chunk nodes in the affected set output.
#[arg(long, default_value_t = false)]
include_chunks: bool,
```

- [ ] **Step 4: Run verification**

Run: `cargo xtask verify`
Expected: PASS — existing tests unaffected, new test passes.

- [ ] **Step 5: Commit**

```bash
git add crates/cli/src/affected.rs crates/cli/src/main.rs
git commit -m "feat(cli): filter chunk nodes from default affected output"
```

---

## Task 6: `@soll/vite` Package

**Files:**
- Create: `packages/vite/package.json`
- Create: `packages/vite/tsconfig.json`
- Create: `packages/vite/build.mjs`
- Create: `packages/vite/README.md`
- Create: `packages/vite/src/index.ts`
- Create: `packages/vite/src/path-utils.ts`
- Create: `packages/vite/src/__tests__/path-utils.test.ts`
- Create: `packages/vite/src/__tests__/index.test.ts`

The Vite plugin extracts chunk→source mappings from Vite's module graph API and writes the chunk overlay via NAPI.

- [ ] **Step 1: Create package.json**

```json
{
  "name": "@marginallyuseful/soll-vite",
  "version": "0.1.0",
  "description": "Vite plugin for soll — produces chunk-to-source mappings for browser test selection",
  "type": "module",
  "main": "./dist/index.cjs",
  "module": "./dist/index.js",
  "types": "./dist/index.d.ts",
  "exports": {
    ".": {
      "import": { "types": "./dist/index.d.ts", "default": "./dist/index.js" },
      "require": { "types": "./dist/index.d.cts", "default": "./dist/index.cjs" }
    }
  },
  "scripts": {
    "build": "node build.mjs",
    "test": "bun test",
    "typecheck": "tsc --noEmit"
  },
  "dependencies": {
    "@marginallyuseful/soll-native": "workspace:*"
  },
  "peerDependencies": {
    "vite": ">=5.0.0"
  },
  "devDependencies": {
    "@marginallyuseful/soll-build-tools": "workspace:*",
    "@types/node": "^20.0.0",
    "oxc-transform": "^0.126.0",
    "typescript": "^5.0.0",
    "vite": "^6.0.0"
  }
}
```

- [ ] **Step 2: Create tsconfig.json**

```json
{
  "extends": "../../tsconfig.base.json",
  "compilerOptions": {
    "target": "ESNext",
    "module": "ESNext",
    "moduleResolution": "bundler",
    "outDir": "dist",
    "declaration": true,
    "noEmit": true,
    "isolatedDeclarations": true,
    "allowImportingTsExtensions": true,
    "strict": true,
    "paths": { "-/*": ["../../*"] }
  },
  "include": ["src"],
  "exclude": ["node_modules", "dist"]
}
```

- [ ] **Step 3: Write path-utils tests**

```typescript
// packages/vite/src/__tests__/path-utils.test.ts
import { describe, test, expect } from "bun:test";
import { toGitRelative, isInsideRoot } from "../path-utils.ts";

describe("toGitRelative", () => {
  test("converts absolute path to git-root-relative", () => {
    expect(toGitRelative("/repo/src/cart.ts", "/repo")).toBe("src/cart.ts");
  });

  test("normalizes backslashes to forward slashes", () => {
    expect(toGitRelative("/repo\\src\\cart.ts", "/repo")).toBe("src/cart.ts");
  });

  test("returns null for paths outside git root", () => {
    expect(toGitRelative("/other/file.ts", "/repo")).toBeNull();
  });
});

describe("isInsideRoot", () => {
  test("returns true for paths inside root", () => {
    expect(isInsideRoot("/repo/src/cart.ts", "/repo")).toBe(true);
  });

  test("returns false for node_modules", () => {
    expect(isInsideRoot("/repo/node_modules/react/index.js", "/repo")).toBe(false);
  });

  test("returns false for paths outside root", () => {
    expect(isInsideRoot("/other/file.ts", "/repo")).toBe(false);
  });
});
```

- [ ] **Step 4: Implement path-utils**

```typescript
// packages/vite/src/path-utils.ts
import * as path from "path";

/**
 * Converts an absolute path to a git-root-relative path with forward slashes.
 * Returns null if the path is outside the git root.
 */
export function toGitRelative(
  absolutePath: string,
  gitRoot: string,
): string | null {
  const normalized = absolutePath.split("\\").join("/");
  const normalizedRoot = gitRoot.split("\\").join("/");
  if (!normalized.startsWith(normalizedRoot + "/") && normalized !== normalizedRoot) {
    return null;
  }
  return normalized.slice(normalizedRoot.length + 1);
}

/**
 * Returns true if the path is inside the git root and not in node_modules.
 */
export function isInsideRoot(absolutePath: string, gitRoot: string): boolean {
  const rel = toGitRelative(absolutePath, gitRoot);
  if (rel === null) return false;
  if (rel.includes("node_modules/")) return false;
  return true;
}
```

- [ ] **Step 5: Run path-utils tests**

Run: `cd packages/vite && bun test src/__tests__/path-utils.test.ts`
Expected: PASS.

- [ ] **Step 6: Implement the Vite plugin**

```typescript
// packages/vite/src/index.ts
import type { Plugin, ResolvedConfig } from "vite";
import { getGitRoot, writeChunkOverlay } from "-/crates/napi/src/index.ts";
import { toGitRelative, isInsideRoot } from "./path-utils.ts";
import * as path from "path";
import * as crypto from "crypto";
import * as fs from "fs";

export interface SollViteConfig {
  /** Git root override (auto-detected if omitted). */
  root?: string;
}

/**
 * Vite plugin for soll — extracts chunk→source mappings from the module graph
 * and writes a chunk overlay for browser test selection.
 */
export default function soll(config: SollViteConfig = {}): Plugin {
  let gitRoot: string;
  let resolvedConfig: ResolvedConfig;

  return {
    name: "soll",
    configResolved(cfg) {
      resolvedConfig = cfg;
      gitRoot = config.root ?? getGitRoot(cfg.root);
    },
    writeBundle(options, bundle) {
      const outDir = options.dir ?? resolvedConfig.build.outDir;
      const absOutDir = path.resolve(resolvedConfig.root, outDir);
      const chunks: Array<{
        chunkPath: string;
        contentHash: Uint8Array;
        sourceFiles: string[];
      }> = [];

      for (const [fileName, chunk] of Object.entries(bundle)) {
        if (chunk.type !== "chunk") continue;

        const absChunkPath = path.resolve(absOutDir, fileName);
        const chunkPath = toGitRelative(absChunkPath, gitRoot);
        if (!chunkPath) continue;

        // Content hash from chunk source.
        const hash = crypto.createHash("sha256").update(chunk.code).digest();
        const contentHash = new Uint8Array(hash.subarray(0, 8));

        // Extract source files from the chunk's module list.
        const sourceFiles: string[] = [];
        for (const moduleId of Object.keys(chunk.modules)) {
          // Vite module IDs are absolute paths.
          const rel = toGitRelative(moduleId, gitRoot);
          if (rel && !rel.includes("node_modules/")) {
            sourceFiles.push(rel);
          }
        }

        chunks.push({ chunkPath, contentHash: Array.from(contentHash) as any, sourceFiles });
      }

      const overlayPath = path.join(gitRoot, ".soll", "chunk-overlay");
      writeChunkOverlay(overlayPath, chunks);
    },
  };
}
```

- [ ] **Step 7: Create build.mjs**

Copy the build pattern from `packages/bun/build.mjs`, updating `SOURCE_FILES` to `["src/index.ts", "src/path-utils.ts"]`.

- [ ] **Step 8: Create README.md**

```markdown
# @marginallyuseful/soll-vite

Vite plugin for soll — produces chunk-to-source mappings for browser test selection.

## Usage

```typescript
import soll from "@marginallyuseful/soll-vite";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [soll()],
});
```
```

- [ ] **Step 9: Run full test suite**

Run: `cd packages/vite && bun test`
Expected: PASS.

- [ ] **Step 10: Commit**

```bash
git add packages/vite/
git commit -m "feat: add @soll/vite bundler plugin for chunk overlay"
```

---

## Task 7: `@soll/playwright` Package

**Files:**
- Create: `packages/playwright/package.json`
- Create: `packages/playwright/tsconfig.json`
- Create: `packages/playwright/build.mjs`
- Create: `packages/playwright/README.md`
- Create: `packages/playwright/src/index.ts`
- Create: `packages/playwright/src/fixture.ts`
- Create: `packages/playwright/src/url-filter.ts`
- Create: `packages/playwright/src/types.ts`
- Create: `packages/playwright/src/__tests__/fixture.test.ts`
- Create: `packages/playwright/src/__tests__/url-filter.test.ts`

The Playwright fixture mixin handles test selection (via soll affected + edge validity) and network recording.

- [ ] **Step 1: Create package.json**

```json
{
  "name": "@marginallyuseful/soll-playwright",
  "version": "0.1.0",
  "description": "Playwright integration for soll — scope E2E test runs to affected files",
  "type": "module",
  "main": "./dist/index.cjs",
  "module": "./dist/index.js",
  "types": "./dist/index.d.ts",
  "exports": {
    ".": {
      "import": { "types": "./dist/index.d.ts", "default": "./dist/index.js" },
      "require": { "types": "./dist/index.d.cts", "default": "./dist/index.cjs" }
    }
  },
  "scripts": {
    "build": "node build.mjs",
    "test": "bun test",
    "typecheck": "tsc --noEmit"
  },
  "dependencies": {
    "@marginallyuseful/soll-native": "workspace:*"
  },
  "peerDependencies": {
    "@playwright/test": ">=1.40.0"
  },
  "devDependencies": {
    "@marginallyuseful/soll-build-tools": "workspace:*",
    "@types/node": "^20.0.0",
    "oxc-transform": "^0.126.0",
    "typescript": "^5.0.0",
    "@playwright/test": "^1.40.0"
  }
}
```

- [ ] **Step 2: Create tsconfig.json and build.mjs**

Same pattern as the Vite package. `SOURCE_FILES`: `["src/index.ts", "src/fixture.ts", "src/url-filter.ts", "src/types.ts"]`.

- [ ] **Step 3: Write URL filter tests**

```typescript
// packages/playwright/src/__tests__/url-filter.test.ts
import { describe, test, expect } from "bun:test";
import { isInScope, isHmrUrl, DEFAULT_HMR_PATTERNS } from "../url-filter.ts";

describe("isInScope", () => {
  test("localhost is always in-scope", () => {
    expect(isInScope("http://localhost:3000/api/orders", new Set())).toBe(true);
    expect(isInScope("http://127.0.0.1:3000/api/orders", new Set())).toBe(true);
    expect(isInScope("http://[::1]:3000/api/orders", new Set())).toBe(true);
  });

  test("configured origins are in-scope", () => {
    const origins = new Set(["http://api.local:4000"]);
    expect(isInScope("http://api.local:4000/api/orders", origins)).toBe(true);
  });

  test("external origins are out-of-scope", () => {
    expect(isInScope("https://cdn.example.com/lib.js", new Set())).toBe(false);
  });
});

describe("isHmrUrl", () => {
  test("filters Vite HMR URLs", () => {
    expect(isHmrUrl("/@vite/client", DEFAULT_HMR_PATTERNS)).toBe(true);
    expect(isHmrUrl("/@react-refresh", DEFAULT_HMR_PATTERNS)).toBe(true);
    expect(isHmrUrl("/node_modules/.vite/chunk.js", DEFAULT_HMR_PATTERNS)).toBe(true);
  });

  test("filters Next.js HMR URLs", () => {
    expect(isHmrUrl("/_next/static/chunks/main.js", DEFAULT_HMR_PATTERNS)).toBe(true);
  });

  test("allows normal asset URLs", () => {
    expect(isHmrUrl("/assets/checkout-a1b2.js", DEFAULT_HMR_PATTERNS)).toBe(false);
    expect(isHmrUrl("/src/App.tsx", DEFAULT_HMR_PATTERNS)).toBe(false);
  });
});
```

- [ ] **Step 4: Implement URL filter**

```typescript
// packages/playwright/src/url-filter.ts

/** Default HMR/infrastructure URL patterns to exclude from recording. */
export const DEFAULT_HMR_PATTERNS = [
  /^\/@vite\//,
  /^\/@react-refresh/,
  /^\/@id\//,
  /^\/node_modules\//,
  /^\/_next\//,
  /^\/__nextjs/,
  /hot-update/,
  /^\/favicon\.ico$/,
];

/** Returns true if the URL belongs to an in-scope origin. */
export function isInScope(url: string, inScopeOrigins: Set<string>): boolean {
  const parsed = new URL(url);
  if (
    parsed.hostname === "localhost" ||
    parsed.hostname === "127.0.0.1" ||
    parsed.hostname === "[::1]"
  ) {
    return true;
  }
  return inScopeOrigins.has(parsed.origin);
}

/** Returns true if the URL path matches an HMR/infrastructure pattern. */
export function isHmrUrl(urlPath: string, patterns: RegExp[]): boolean {
  return patterns.some((p) => p.test(urlPath));
}

/** Strips origin from a URL, returning just the path. */
export function stripOrigin(url: string): string {
  return new URL(url).pathname;
}
```

- [ ] **Step 5: Run URL filter tests**

Run: `cd packages/playwright && bun test src/__tests__/url-filter.test.ts`
Expected: PASS.

- [ ] **Step 6: Write types**

```typescript
// packages/playwright/src/types.ts

/** Configuration for the soll Playwright fixture. */
export interface SollPlaywrightConfig {
  /** Glob patterns for tests that always run regardless of mapping. */
  alwaysRun?: string[];
  /** File patterns that trigger ALL tests when changed. */
  runAllTriggers?: string[];
  /** Base branch for git diff (auto-detected if omitted). */
  baseBranch?: string;
  /** Additional in-scope origins for recording. */
  inScopeOrigins?: string[];
  /** URL patterns for HMR/dev-server infrastructure to ignore. */
  hmrPatterns?: RegExp[];
}

/** A test→chunk edge as returned by the NAPI. */
export interface TestChunkEdge {
  testPath: string;
  chunkPath: string;
  testContentHash: Uint8Array;
  chunkContentHash: Uint8Array;
  sourceFiles: string[];
  recordedUrls: string[];
}
```

- [ ] **Step 7: Implement the fixture**

```typescript
// packages/playwright/src/fixture.ts
import type { Page, BrowserContext, TestInfo } from "@playwright/test";
import {
  Soll,
  getGitRoot,
  getChangedFiles,
  loadTestChunkEdges,
  appendTestChunkEdge,
} from "-/crates/napi/src/index.ts";
import { isInScope, isHmrUrl, stripOrigin, DEFAULT_HMR_PATTERNS } from "./url-filter.ts";
import type { SollPlaywrightConfig } from "./types.ts";
import * as path from "path";
import * as crypto from "crypto";
import * as fs from "fs";

/** Computes 8-byte content hash of a file. */
function fileContentHash(filePath: string): Uint8Array {
  const content = fs.readFileSync(filePath);
  const hash = crypto.createHash("sha256").update(content).digest();
  return new Uint8Array(hash.subarray(0, 8));
}

/**
 * Core fixture logic: selection check and network recording.
 *
 * This is the implementation behind `sollFixtures`. It handles:
 * 1. Loading test→chunk edges and checking validity
 * 2. Computing affected set via soll
 * 3. Skipping unaffected tests
 * 4. Recording network URLs during test execution
 * 5. Writing updated edges after test completion
 */
export async function sollPageFixture(
  page: Page,
  context: BrowserContext,
  use: (page: Page) => Promise<void>,
  testInfo: TestInfo,
  config: SollPlaywrightConfig,
): Promise<void> {
  const gitRoot = getGitRoot();
  const changedFiles = getChangedFiles(gitRoot, config.baseBranch);
  const edgeStorePath = path.join(gitRoot, ".soll", "playwright", "edges");
  const overlayPath = path.join(gitRoot, ".soll", "chunk-overlay");

  // Build graph and merge chunk overlay.
  const scope = new Soll({ root: gitRoot, include: [] });
  if (fs.existsSync(overlayPath)) {
    scope.mergeChunkOverlay(overlayPath);
  }

  // Selection: should this test run?
  const testFile = path.relative(gitRoot, testInfo.file).split(path.sep).join("/");
  const testKey = `${testFile}::${testInfo.project.name}`;

  const shouldRun = computeSelection(
    scope,
    testKey,
    testFile,
    gitRoot,
    changedFiles,
    edgeStorePath,
    testInfo,
    config,
  );

  if (!shouldRun) {
    testInfo.skip(true, "soll: not affected");
    await use(page);
    return;
  }

  // Recording: instrument page to collect URLs.
  const inScopeOrigins = new Set(config.inScopeOrigins ?? []);
  const hmrPatterns = config.hmrPatterns ?? DEFAULT_HMR_PATTERNS;
  const recordedUrls: string[] = [];

  const recordResponse = (url: string) => {
    if (!isInScope(url, inScopeOrigins)) return;
    const urlPath = stripOrigin(url);
    if (isHmrUrl(urlPath, hmrPatterns)) return;
    recordedUrls.push(urlPath);
  };

  page.on("response", (response) => recordResponse(response.url()));
  context.on("page", (newPage) => {
    newPage.on("response", (response) => recordResponse(response.url()));
  });

  await use(page);

  // Post-test: resolve URLs to chunk nodes and write edges.
  writeEdges(scope, testKey, testFile, gitRoot, recordedUrls, edgeStorePath);
}

function computeSelection(
  scope: InstanceType<typeof Soll>,
  testKey: string,
  testFile: string,
  gitRoot: string,
  changedFiles: string[],
  edgeStorePath: string,
  testInfo: TestInfo,
  config: SollPlaywrightConfig,
): boolean {
  // Always-run patterns.
  if (config.alwaysRun?.some((p) => new RegExp(p).test(testFile))) return true;

  // Run-all triggers.
  if (config.runAllTriggers?.some((p) => changedFiles.some((f) => new RegExp(p).test(f)))) {
    return true;
  }

  // No changed files = nothing to select against.
  if (changedFiles.length === 0) return false;

  // Test file itself changed.
  if (changedFiles.includes(testFile)) return true;

  // Load edges for this test.
  const allEdges = loadTestChunkEdges(edgeStorePath);
  const testEdges = allEdges.filter((e: any) => e.testPath === testKey);

  // No edges = new test, always run.
  if (testEdges.length === 0) return true;

  // Compute affected set.
  const affected = scope.getAffectedFiles(changedFiles);
  const affectedPaths = new Set(affected.affectedFiles.map((f: any) => f.path));

  // Check if any chunk this test loaded is in the affected set.
  for (const edge of testEdges) {
    if (affectedPaths.has(edge.chunkPath)) return true;

    // Stale edge fallback: check annotation sourceFiles.
    for (const sf of edge.sourceFiles) {
      if (changedFiles.includes(sf)) return true;
    }
  }

  // Static import graph: page objects, fixtures.
  if (affectedPaths.has(testFile)) return true;

  return false;
}

function writeEdges(
  scope: InstanceType<typeof Soll>,
  testKey: string,
  testFile: string,
  gitRoot: string,
  recordedUrls: string[],
  edgeStorePath: string,
): void {
  const testContentHash = Array.from(fileContentHash(path.join(gitRoot, testFile)));

  // Group URLs by chunk — resolve each URL to a chunk node in the graph.
  const graph = scope.graph;
  const files = scope.getFiles();

  // Find chunk nodes: nodes with kind=chunk annotation.
  const chunkNodes = files.filter((f: string) => f.startsWith("dist/"));

  for (const url of [...new Set(recordedUrls)]) {
    // Try to match URL to a chunk node path.
    const urlPath = url.startsWith("/") ? url.slice(1) : url;
    const matchingChunk = chunkNodes.find((c: string) => c.endsWith(urlPath) || urlPath.endsWith(c.split("/").pop()!));

    if (matchingChunk) {
      const chunkContentHash = Array.from(
        fileContentHash(path.join(gitRoot, matchingChunk)),
      );
      const chunkNode = scope.getAffectedFiles([matchingChunk]);
      const sourceFiles = chunkNode.affectedFiles
        .map((f: any) => f.path)
        .filter((p: string) => !p.startsWith("dist/"));

      appendTestChunkEdge(edgeStorePath, {
        testPath: testKey,
        chunkPath: matchingChunk,
        testContentHash: testContentHash,
        chunkContentHash: chunkContentHash,
        sourceFiles: sourceFiles,
        recordedUrls: [url],
      });
    }
  }
}
```

- [ ] **Step 8: Implement the index (fixture mixin + convenience exports)**

```typescript
// packages/playwright/src/index.ts
import { test as base, expect } from "@playwright/test";
import { sollPageFixture } from "./fixture.ts";
import type { SollPlaywrightConfig } from "./types.ts";

export type { SollPlaywrightConfig } from "./types.ts";
export { expect };

/**
 * Fixture mixin for existing Playwright fixture chains.
 *
 * Compose into your test fixtures:
 * ```typescript
 * import { sollFixtures } from "@marginallyuseful/soll-playwright";
 * export const test = base.extend(sollFixtures);
 * ```
 */
export const sollFixtures = {
  sollConfig: [{} as SollPlaywrightConfig, { option: true }],
  page: async (
    { page, context, sollConfig }: { page: any; context: any; sollConfig: SollPlaywrightConfig },
    use: any,
    testInfo: any,
  ) => {
    await sollPageFixture(page, context, use, testInfo, sollConfig);
  },
};

/** Pre-composed test with soll fixture for zero-fixture users. */
export const test = base.extend(sollFixtures as any);
```

- [ ] **Step 9: Create README.md**

```markdown
# @marginallyuseful/soll-playwright

Playwright integration for soll — scope E2E test runs to affected files.

## Usage

Compose into your existing fixtures:

```typescript
import { sollFixtures } from "@marginallyuseful/soll-playwright";
import { test as base } from "@playwright/test";

export const test = base.extend(sollFixtures);
```

Or use the convenience export (no custom fixtures):

```typescript
import { test, expect } from "@marginallyuseful/soll-playwright";
```
```

- [ ] **Step 10: Run tests**

Run: `cd packages/playwright && bun test`
Expected: PASS.

- [ ] **Step 11: Commit**

```bash
git add packages/playwright/
git commit -m "feat: add @soll/playwright fixture mixin for browser test selection"
```

---

## Task 8: Workspace Wiring and Verification

**Files:**
- Modify: `package.json` (root — already has `packages/*` in workspaces, no change needed)
- Run full verification

- [ ] **Step 1: Install dependencies**

```bash
bun install
```

- [ ] **Step 2: Build all packages**

```bash
bun run build
```

Expected: All packages build successfully including new `packages/vite` and `packages/playwright`.

- [ ] **Step 3: Run full verification**

```bash
cargo xtask verify
```

Expected: PASS — Rust fmt, clippy, nextest all pass. TypeScript format, build, typecheck, test all pass.

- [ ] **Step 4: Commit any wiring fixes**

If `bun install` updated `bun.lock` or similar:

```bash
git add bun.lock
git commit -m "chore: add soll-vite and soll-playwright to workspace"
```

---
