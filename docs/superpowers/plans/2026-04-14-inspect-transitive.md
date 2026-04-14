# Inspect: Transitive Graph Analysis, SVG Rendering, and Annotations — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Extend `soll inspect` with full transitive closure (both directions), annotation surfacing, display/structural filtering, and SVG graph rendering — all in a new `crates/cli_inspect/` crate.

**Architecture:** New `crates/cli_inspect/` crate owns the entire inspect pipeline. BFS traversal in both directions collects the transitive subgraph. Annotations are surfaced as `HashMap<String, serde_json::Value>` (same as `affected`). Structural filters prune edges during BFS; display filters control annotation visibility in output. SVG rendering uses a simple tree layout with the `svg` crate. The main `crates/cli/` delegates to this crate.

**Tech Stack:** Rust, serde/serde_json, `svg` crate (SVG generation), `reingold-tilford` crate (tree layout, fallback to hand-rolled if unsuitable)

**Spec:** `docs/superpowers/specs/2026-04-14-inspect-transitive-design.md`

---

## File Structure

```
crates/cli_inspect/
  Cargo.toml
  README.md
  src/
    lib.rs              # Public API: inspect(), render_svg(), re-exports
    output.rs           # InspectData, InspectNode, InspectEdge, InspectOptions, OutputFormat
    filter.rs           # Predicate parsing, StructuralFilter, DisplayFilter
    traverse.rs         # BFS in both directions with structural filtering
    annotate.rs         # Node annotation extraction with display filtering
    svg.rs              # DAG-to-tree conversion, layout, SVG rendering

crates/cli_inspect/tests/
    output_tests.rs     # Serialization round-trip tests
    filter_tests.rs     # Predicate parsing and matching tests
    traverse_tests.rs   # BFS traversal tests (both directions, cycles, filtering)
    annotate_tests.rs   # Annotation extraction and display filtering tests
    svg_tests.rs        # SVG rendering tests

Modified:
  crates/cli/Cargo.toml             # Add soll-cli-inspect dependency
  crates/cli/src/lib.rs             # Remove pub mod inspect, keep for backward compat or remove
  crates/cli/src/main.rs            # Update InspectArgs, run_inspect delegates to cli_inspect
  crates/cli/tests/inspect_cli_tests.rs  # Update to use new API
```

---

### Task 1: Scaffold `crates/cli_inspect/` with output types

**Files:**
- Create: `crates/cli_inspect/Cargo.toml`
- Create: `crates/cli_inspect/src/lib.rs`
- Create: `crates/cli_inspect/src/output.rs`
- Create: `crates/cli_inspect/tests/output_tests.rs`
- Create: `crates/cli_inspect/README.md`

- [ ] **Step 1: Write the failing test**

Create `crates/cli_inspect/tests/output_tests.rs`:

```rust
//! Serialization tests for inspect output types.

use soll_cli_inspect::output::{InspectData, InspectEdge, InspectNode};
use std::collections::HashMap;

#[test]
fn inspect_data_serializes_to_expected_json_shape() {
    let data = InspectData {
        root: "src/a.ts".to_string(),
        nodes: vec![
            InspectNode {
                path: "src/a.ts".to_string(),
                annotations: HashMap::new(),
            },
            InspectNode {
                path: "src/b.ts".to_string(),
                annotations: HashMap::new(),
            },
        ],
        edges: vec![InspectEdge {
            from: "src/b.ts".to_string(),
            to: "src/a.ts".to_string(),
            kind: "Resolved".to_string(),
            is_type_only: false,
            symbols: vec!["foo".to_string()],
        }],
        node_count: 2,
        edge_count: 1,
    };

    let json = serde_json::to_value(&data).expect("must serialize");

    assert_eq!(json["root"], "src/a.ts");
    assert_eq!(json["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(json["nodes"][0]["path"], "src/a.ts");
    assert!(json["nodes"][0]["annotations"].is_object());
    assert_eq!(json["edges"].as_array().unwrap().len(), 1);
    assert_eq!(json["edges"][0]["from"], "src/b.ts");
    assert_eq!(json["edges"][0]["to"], "src/a.ts");
    assert_eq!(json["edges"][0]["kind"], "Resolved");
    assert_eq!(json["edges"][0]["isTypeOnly"], false);
    assert_eq!(json["edges"][0]["symbols"][0], "foo");
    assert_eq!(json["nodeCount"], 2);
    assert_eq!(json["edgeCount"], 1);
}

#[test]
fn inspect_node_annotations_serialize_as_json_values() {
    let mut annotations = HashMap::new();
    annotations.insert(
        "barrel".to_string(),
        serde_json::json!({"hasStarExport": true}),
    );

    let node = InspectNode {
        path: "src/index.ts".to_string(),
        annotations,
    };

    let json = serde_json::to_value(&node).expect("must serialize");
    assert_eq!(json["annotations"]["barrel"]["hasStarExport"], true);
}
```

- [ ] **Step 2: Create `Cargo.toml`**

Create `crates/cli_inspect/Cargo.toml`:

```toml
[package]
name = "soll-cli-inspect"
version = "0.1.0"
edition.workspace = true
license.workspace = true

[lib]
name = "soll_cli_inspect"
path = "src/lib.rs"

[dependencies]
soll-core = { path = "../core" }
soll-graph = { path = "../graph" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"

[dev-dependencies]
serde_json = "1"
```

- [ ] **Step 3: Create `src/output.rs` with types**

Create `crates/cli_inspect/src/output.rs`:

```rust
//! Output types for the `soll inspect` sub-command.
//!
//! Defines the JSON payload shape for inspect results. Node shape aligns with
//! `AffectedFileEntry` from the `affected` command: `{ path, annotations }`
//! where annotations is `HashMap<String, serde_json::Value>`.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Serialize;

/// A node in the inspect output graph.
///
/// Represents a file in the transitive closure. The `annotations` map
/// contains all node-level metadata (barrel info, language-specific data, etc.)
/// serialized as JSON values — same shape as `AffectedFileEntry.annotations`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectNode {
    /// Git-root-relative path to the file.
    pub path: String,
    /// Key-value annotations from the graph node, serialized as JSON values.
    pub annotations: HashMap<String, serde_json::Value>,
}

/// A directed edge in the inspect output graph.
///
/// Represents an import relationship: `from` imports symbols from `to`.
/// Edge metadata is represented as structured fields (not an annotation bag)
/// because edges have a fixed set of properties.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectEdge {
    /// Git-root-relative path of the importing file.
    pub from: String,
    /// Git-root-relative path of the imported file.
    pub to: String,
    /// Edge classification: "Resolved", "Unresolved", "TypeOnly", "Dynamic", "SideEffect".
    pub kind: String,
    /// Whether this is a type-only import.
    pub is_type_only: bool,
    /// Symbol names carried by this edge. Empty for file-level edges.
    pub symbols: Vec<String>,
}

/// The data payload for the inspect command.
///
/// Contains the full transitive subgraph reachable from the inspected file
/// in both directions (dependencies and dependents). Wraps in a
/// `CliResponse<InspectData>` envelope for JSON output.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectData {
    /// Git-root-relative path of the inspected file (the BFS root).
    pub root: String,
    /// All nodes in the transitive closure (dependencies + dependents + root).
    pub nodes: Vec<InspectNode>,
    /// All edges in the transitive closure.
    pub edges: Vec<InspectEdge>,
    /// Total number of nodes in the subgraph.
    pub node_count: usize,
    /// Total number of edges in the subgraph.
    pub edge_count: usize,
}

/// Output format for the inspect command.
#[derive(Debug, Clone, Default)]
pub enum OutputFormat {
    /// JSON output (default). Wrapped in CliResponse envelope.
    #[default]
    Json,
    /// SVG graph rendering.
    Svg,
}

/// Options controlling inspect behavior.
#[derive(Debug, Default)]
pub struct InspectOptions {
    /// Output format selection.
    pub format: OutputFormat,
    /// File path for SVG output. `None` means stdout.
    pub output_path: Option<PathBuf>,
    /// Display filter controlling which annotation keys appear in output.
    pub display_filter: DisplayFilter,
    /// Structural filter controlling which edges are traversed during BFS.
    pub structural_filter: StructuralFilter,
}

/// Controls which annotation keys appear in the output.
///
/// `Hide` and `Show` are mutually exclusive. `None` means show all.
#[derive(Debug, Default)]
pub enum DisplayFilter {
    /// Show all annotation keys (default).
    #[default]
    All,
    /// Hide these annotation keys, show everything else.
    Hide(Vec<String>),
    /// Show only these annotation keys, hide everything else.
    Show(Vec<String>),
}

/// Controls which edges are followed during BFS traversal.
///
/// `Exclude` and `Include` are mutually exclusive. `None` means follow all.
#[derive(Debug, Default)]
pub enum StructuralFilter {
    /// Follow all edges (default).
    #[default]
    All,
    /// Skip edges matching any of these predicates.
    Exclude(Vec<FilterPredicate>),
    /// Follow only edges matching all of these predicates.
    Include(Vec<FilterPredicate>),
}

/// A single predicate for edge filtering.
///
/// Parsed from `<field>=<value>` syntax (e.g. `kind=TypeOnly`).
#[derive(Debug, Clone)]
pub struct FilterPredicate {
    /// The edge field to match against (e.g. "kind").
    pub field: String,
    /// The value to compare (e.g. "TypeOnly").
    pub value: String,
}
```

- [ ] **Step 4: Create `src/lib.rs`**

Create `crates/cli_inspect/src/lib.rs`:

```rust
//! Inspect pipeline for the `soll inspect` sub-command.
//!
//! Computes the full transitive closure of both dependencies and dependents
//! for a given file, surfaces all node annotations, and supports both JSON
//! and SVG output with display and structural filtering.

pub mod output;
```

- [ ] **Step 5: Create `README.md`**

Create `crates/cli_inspect/README.md`:

```markdown
# soll-cli-inspect

Inspect pipeline for the `soll inspect` sub-command.

## Why this crate exists

Encapsulates the full inspect feature: transitive BFS traversal in both
directions, annotation surfacing, display/structural filtering, and SVG
graph rendering. Extracted from `soll-cli` so the inspect logic is
independently testable and doesn't bloat the main CLI crate.

## Architecture

Sits between `soll-graph` (which owns the `ImportGraph` data structure) and
`soll-cli` (which owns the CLI argument parsing and output envelope). This
crate takes a `GraphBuildResult` and `InspectOptions`, and returns an
`InspectData` payload or SVG string.

## Usage

Called from `soll-cli`'s `run_inspect()` function. Not intended for direct
use outside the CLI.

## Development

```bash
cargo nextest run -p soll-cli-inspect
```
```

- [ ] **Step 6: Run test to verify it fails then passes**

Run: `cargo nextest run -p soll-cli-inspect --test output_tests -v`
Expected: PASS (types compile and serialize correctly)

- [ ] **Step 7: Commit**

```bash
git add crates/cli_inspect/
git commit -m "feat(cli_inspect): scaffold crate with output types and serialization tests"
```

---

### Task 2: Filter predicate parsing and matching

**Files:**
- Create: `crates/cli_inspect/src/filter.rs`
- Modify: `crates/cli_inspect/src/lib.rs`
- Create: `crates/cli_inspect/tests/filter_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/cli_inspect/tests/filter_tests.rs`:

```rust
//! Tests for predicate parsing and edge matching.

use soll_cli_inspect::filter::{parse_predicate, predicate_matches_edge};
use soll_cli_inspect::output::FilterPredicate;
use soll_graph::types::EdgeKind;

#[test]
fn parse_predicate_splits_on_equals() {
    let pred = parse_predicate("kind=TypeOnly").expect("must parse");
    assert_eq!(pred.field, "kind");
    assert_eq!(pred.value, "TypeOnly");
}

#[test]
fn parse_predicate_rejects_missing_equals() {
    let result = parse_predicate("kindTypeOnly");
    assert!(result.is_err());
}

#[test]
fn parse_predicate_rejects_empty_field() {
    let result = parse_predicate("=TypeOnly");
    assert!(result.is_err());
}

#[test]
fn parse_predicate_rejects_empty_value() {
    let result = parse_predicate("kind=");
    assert!(result.is_err());
}

#[test]
fn predicate_matches_edge_kind_resolved() {
    let pred = FilterPredicate {
        field: "kind".to_string(),
        value: "Resolved".to_string(),
    };
    assert!(predicate_matches_edge(&pred, EdgeKind::Resolved, false));
    assert!(!predicate_matches_edge(&pred, EdgeKind::TypeOnly, false));
}

#[test]
fn predicate_matches_edge_kind_type_only_via_flag() {
    let pred = FilterPredicate {
        field: "kind".to_string(),
        value: "TypeOnly".to_string(),
    };
    // is_type_only flag overrides EdgeKind::Resolved to "TypeOnly"
    assert!(predicate_matches_edge(&pred, EdgeKind::Resolved, true));
    assert!(!predicate_matches_edge(&pred, EdgeKind::Resolved, false));
}

#[test]
fn predicate_matches_edge_kind_side_effect() {
    let pred = FilterPredicate {
        field: "kind".to_string(),
        value: "SideEffect".to_string(),
    };
    assert!(predicate_matches_edge(&pred, EdgeKind::SideEffect, false));
    assert!(!predicate_matches_edge(&pred, EdgeKind::Resolved, false));
}

#[test]
fn predicate_with_unknown_field_never_matches() {
    let pred = FilterPredicate {
        field: "unknown".to_string(),
        value: "foo".to_string(),
    };
    assert!(!predicate_matches_edge(&pred, EdgeKind::Resolved, false));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-cli-inspect --test filter_tests -v`
Expected: FAIL (module `filter` does not exist)

- [ ] **Step 3: Implement `src/filter.rs`**

Create `crates/cli_inspect/src/filter.rs`:

```rust
//! Predicate parsing and edge matching for structural and display filters.
//!
//! Predicates use `<field>=<value>` syntax. For structural filters, predicates
//! match against edge properties during BFS traversal. The `kind` field uses
//! the same canonical string representation as the JSON output (e.g. "Resolved",
//! "TypeOnly"), with `is_type_only` taking precedence over the stored `EdgeKind`.

use soll_graph::types::EdgeKind;

use crate::output::FilterPredicate;

/// Parses a `<field>=<value>` string into a [`FilterPredicate`].
///
/// Returns an error string if the input is missing the `=` separator,
/// or if either the field or value is empty.
pub fn parse_predicate(input: &str) -> Result<FilterPredicate, String> {
    let (field, value) = input
        .split_once('=')
        .ok_or_else(|| format!("invalid predicate '{input}': expected <field>=<value>"))?;
    if field.is_empty() {
        return Err(format!("invalid predicate '{input}': field is empty"));
    }
    if value.is_empty() {
        return Err(format!("invalid predicate '{input}': value is empty"));
    }
    Ok(FilterPredicate {
        field: field.to_string(),
        value: value.to_string(),
    })
}

/// Converts an [`EdgeKind`] and `is_type_only` flag to a canonical display string.
///
/// The `is_type_only` flag takes precedence: a resolved edge with `is_type_only: true`
/// is reported as `"TypeOnly"`.
fn edge_kind_str(kind: EdgeKind, is_type_only: bool) -> &'static str {
    if is_type_only {
        return "TypeOnly";
    }
    match kind {
        EdgeKind::Resolved => "Resolved",
        EdgeKind::Unresolved => "Unresolved",
        EdgeKind::TypeOnly => "TypeOnly",
        EdgeKind::Dynamic => "Dynamic",
        EdgeKind::SideEffect => "SideEffect",
    }
}

/// Tests whether a predicate matches the given edge properties.
///
/// Currently supports the `kind` field, which is compared against the canonical
/// edge kind string (with `is_type_only` precedence). Unknown fields never match.
pub fn predicate_matches_edge(
    predicate: &FilterPredicate,
    kind: EdgeKind,
    is_type_only: bool,
) -> bool {
    match predicate.field.as_str() {
        "kind" => edge_kind_str(kind, is_type_only) == predicate.value,
        _ => false,
    }
}
```

- [ ] **Step 4: Update `src/lib.rs` to export filter module**

Update `crates/cli_inspect/src/lib.rs` to add:

```rust
pub mod filter;
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo nextest run -p soll-cli-inspect --test filter_tests -v`
Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add crates/cli_inspect/
git commit -m "feat(cli_inspect): add predicate parsing and edge matching for filters"
```

---

### Task 3: BFS traversal in both directions with structural filtering

**Files:**
- Create: `crates/cli_inspect/src/traverse.rs`
- Modify: `crates/cli_inspect/src/lib.rs`
- Create: `crates/cli_inspect/tests/traverse_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/cli_inspect/tests/traverse_tests.rs`:

```rust
//! Tests for BFS traversal with structural filtering.

use std::path::Path;

use soll_cli_inspect::output::{FilterPredicate, StructuralFilter};
use soll_cli_inspect::traverse::traverse;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use std::path::PathBuf;

/// Build a graph from in-memory TS files rooted at `/p`.
fn build(fs: &MemoryFs, files: &[&str]) -> soll_graph::facts_pipeline::GraphBuildResult {
    let paths: Vec<PathBuf> = files.iter().map(|s| PathBuf::from(s)).collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &paths,
        root: Path::new("/p"),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    result
}

#[test]
fn traverse_single_file_returns_just_root() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let subgraph = traverse("src/a.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    assert_eq!(subgraph.nodes.len(), 1);
    assert_eq!(subgraph.nodes[0].0, "src/a.ts");
    assert!(subgraph.edges.is_empty());
}

#[test]
fn traverse_forward_finds_transitive_dependencies() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';\nexport const b = a;");
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);

    // Inspect b.ts: forward should find a.ts, reverse should find c.ts
    let subgraph = traverse("src/b.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    let paths: Vec<&str> = subgraph.nodes.iter().map(|n| n.0.as_str()).collect();
    assert!(paths.contains(&"src/a.ts"), "must find transitive dependency a.ts");
    assert!(paths.contains(&"src/b.ts"), "must include root b.ts");
    assert!(paths.contains(&"src/c.ts"), "must find transitive dependent c.ts");
}

#[test]
fn traverse_reverse_finds_transitive_dependents() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';\nexport const b = a;");
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);

    // Inspect a.ts: reverse BFS should find b.ts and c.ts
    let subgraph = traverse("src/a.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    let paths: Vec<&str> = subgraph.nodes.iter().map(|n| n.0.as_str()).collect();
    assert!(paths.contains(&"src/b.ts"), "must find direct dependent b.ts");
    assert!(paths.contains(&"src/c.ts"), "must find transitive dependent c.ts");
}

#[test]
fn traverse_deduplicates_nodes_reachable_from_both_directions() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';\nexport const b = a;");
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);

    let subgraph = traverse("src/b.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    // b.ts should appear exactly once even though it's reachable from both BFS passes
    let b_count = subgraph.nodes.iter().filter(|n| n.0 == "src/b.ts").count();
    assert_eq!(b_count, 1, "root node must appear exactly once");
}

#[test]
fn traverse_cycle_terminates() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "import { b } from './b';\nexport const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';\nexport const b = 1;");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let subgraph = traverse("src/a.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    // Both nodes reachable, no infinite loop
    assert_eq!(subgraph.nodes.len(), 2);
}

#[test]
fn traverse_structural_exclude_prunes_type_only_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/types.ts", "export type Foo = string;");
    fs.add_file("/p/src/a.ts", "import type { Foo } from './types';\nexport const a: Foo = 'x';");

    let result = build(&fs, &["/p/src/types.ts", "/p/src/a.ts"]);

    let filter = StructuralFilter::Exclude(vec![FilterPredicate {
        field: "kind".to_string(),
        value: "TypeOnly".to_string(),
    }]);
    let subgraph = traverse("src/a.ts", Path::new("/p"), &result, &filter)
        .expect("must find file");

    // types.ts should be pruned because the only edge to it is TypeOnly
    let paths: Vec<&str> = subgraph.nodes.iter().map(|n| n.0.as_str()).collect();
    assert!(!paths.contains(&"src/types.ts"), "type-only dependency must be pruned");
}

#[test]
fn traverse_structural_include_keeps_only_matching_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import type { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let filter = StructuralFilter::Include(vec![FilterPredicate {
        field: "kind".to_string(),
        value: "Resolved".to_string(),
    }]);
    let subgraph = traverse("src/b.ts", Path::new("/p"), &result, &filter)
        .expect("must find file");

    // Only b.ts should remain — the edge to a.ts is TypeOnly, not Resolved
    assert_eq!(subgraph.nodes.len(), 1);
    assert_eq!(subgraph.nodes[0].0, "src/b.ts");
}

#[test]
fn traverse_unknown_file_returns_none() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let subgraph = traverse("src/missing.ts", Path::new("/p"), &result, &StructuralFilter::All);

    assert!(subgraph.is_none(), "unknown file must return None");
}

#[test]
fn traverse_collects_edges_with_metadata() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const foo = 1;");
    fs.add_file("/p/src/b.ts", "import { foo } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let subgraph = traverse("src/b.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    assert!(!subgraph.edges.is_empty(), "must have at least one edge");
    let edge = &subgraph.edges[0];
    assert_eq!(edge.1, "src/b.ts"); // from
    assert_eq!(edge.2, "src/a.ts"); // to
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-cli-inspect --test traverse_tests -v`
Expected: FAIL (module `traverse` does not exist)

- [ ] **Step 3: Implement `src/traverse.rs`**

Create `crates/cli_inspect/src/traverse.rs`:

```rust
//! BFS traversal for computing the transitive closure in both directions.
//!
//! Given a root file, performs two BFS passes:
//! 1. **Forward** — follows `imports(file_id)` to find transitive dependencies.
//! 2. **Reverse** — follows `imported_by(file_id)` to find transitive dependents.
//!
//! Results are merged into a single subgraph. Structural filters prune edges
//! during traversal so that filtered-out subtrees are excluded entirely.

use std::collections::{HashSet, VecDeque};
use std::path::Path;

use soll_core::path::normalize_path;
use soll_core::FileId;
use soll_graph::facts_pipeline::GraphBuildResult;
use soll_graph::types::{EdgeKind, FileEdge};

use crate::filter::predicate_matches_edge;
use crate::output::{FilterPredicate, StructuralFilter};

/// An intermediate subgraph result from BFS traversal.
///
/// Contains raw data that the caller converts into `InspectData` by applying
/// display filters and resolving annotations. Node tuples are
/// `(path, file_id)` for downstream annotation lookup. Edge tuples are
/// `(from_file_id, from_path, to_path, kind_str, is_type_only, symbols)`.
pub struct TraversalResult {
    /// Nodes as `(git-root-relative path, FileId)`.
    pub nodes: Vec<(String, FileId)>,
    /// Edges as `(from_file_id, from_path, to_path, kind_str, is_type_only, symbols)`.
    pub edges: Vec<(FileId, String, String, String, bool, Vec<String>)>,
}

/// Computes the transitive closure from `file_path` in both directions.
///
/// Returns `None` if `file_path` is not found in the graph. Otherwise returns
/// all nodes and edges reachable via forward (imports) and reverse (imported_by)
/// BFS, with structural filtering applied during traversal.
pub fn traverse(
    file_path: &str,
    root: &Path,
    result: &GraphBuildResult,
    structural_filter: &StructuralFilter,
) -> Option<TraversalResult> {
    let abs_path = normalize_path(&root.join(file_path));

    // Find the root node.
    let root_node = result.graph.nodes().find(|n| {
        n.path.as_str() == file_path || normalize_path(&n.path.to_path(root)) == abs_path
    })?;

    let root_id = root_node.file_id;
    let mut visited: HashSet<FileId> = HashSet::new();
    let mut collected_edges: Vec<(FileId, String, String, String, bool, Vec<String>)> = Vec::new();

    visited.insert(root_id);

    // Forward BFS: follow imports to find dependencies.
    bfs_direction(
        root_id,
        result,
        root,
        structural_filter,
        &mut visited,
        &mut collected_edges,
        Direction::Forward,
    );

    // Reverse BFS: follow imported_by to find dependents.
    bfs_direction(
        root_id,
        result,
        root,
        structural_filter,
        &mut visited,
        &mut collected_edges,
        Direction::Reverse,
    );

    // Build node list from visited set.
    let nodes: Vec<(String, FileId)> = visited
        .iter()
        .filter_map(|&fid| {
            let node = result.graph.node(fid)?;
            Some((node.path.as_str().to_owned(), fid))
        })
        .collect();

    Some(TraversalResult {
        nodes,
        edges: collected_edges,
    })
}

/// BFS direction selector.
enum Direction {
    Forward,
    Reverse,
}

/// Runs BFS in one direction, collecting newly discovered nodes and edges.
fn bfs_direction(
    start: FileId,
    result: &GraphBuildResult,
    root: &Path,
    structural_filter: &StructuralFilter,
    visited: &mut HashSet<FileId>,
    collected_edges: &mut Vec<(FileId, String, String, String, bool, Vec<String>)>,
    direction: Direction,
) {
    let mut queue: VecDeque<FileId> = VecDeque::new();
    queue.push_back(start);

    while let Some(current) = queue.pop_front() {
        let edges: Vec<&FileEdge> = match direction {
            Direction::Forward => result.graph.imports(current).collect(),
            Direction::Reverse => result.graph.imported_by(current).collect(),
        };

        for edge in edges {
            if !should_follow_edge(edge, structural_filter) {
                continue;
            }

            let (from_id, to_id) = match direction {
                Direction::Forward => (edge.from, edge.to),
                Direction::Reverse => (edge.from, edge.to),
            };

            let neighbor = match direction {
                Direction::Forward => edge.to,
                Direction::Reverse => edge.from,
            };

            // Collect edge metadata.
            let from_path = resolve_path(from_id, result, root);
            let to_path = resolve_path(to_id, result, root);
            let kind_str = edge_kind_str(edge.kind, edge.is_type_only).to_string();
            let symbols = edge
                .symbol_flow
                .as_ref()
                .map(|f| {
                    f.names
                        .iter()
                        .map(|sym| sym.resolve(&result.interner).to_string())
                        .collect()
                })
                .unwrap_or_default();

            collected_edges.push((from_id, from_path, to_path, kind_str, edge.is_type_only, symbols));

            // Enqueue neighbor if not yet visited.
            if visited.insert(neighbor) {
                queue.push_back(neighbor);
            }
        }
    }
}

/// Tests whether an edge should be followed given the structural filter.
fn should_follow_edge(edge: &FileEdge, filter: &StructuralFilter) -> bool {
    match filter {
        StructuralFilter::All => true,
        StructuralFilter::Exclude(predicates) => {
            // Skip if ANY predicate matches.
            !predicates
                .iter()
                .any(|p| predicate_matches_edge(p, edge.kind, edge.is_type_only))
        }
        StructuralFilter::Include(predicates) => {
            // Follow only if ALL predicates match.
            predicates
                .iter()
                .all(|p| predicate_matches_edge(p, edge.kind, edge.is_type_only))
        }
    }
}

/// Converts an [`EdgeKind`] and `is_type_only` flag to a canonical display string.
fn edge_kind_str(kind: EdgeKind, is_type_only: bool) -> &'static str {
    if is_type_only {
        return "TypeOnly";
    }
    match kind {
        EdgeKind::Resolved => "Resolved",
        EdgeKind::Unresolved => "Unresolved",
        EdgeKind::TypeOnly => "TypeOnly",
        EdgeKind::Dynamic => "Dynamic",
        EdgeKind::SideEffect => "SideEffect",
    }
}

/// Resolves a [`FileId`] to a git-root-relative path string.
fn resolve_path(file_id: FileId, result: &GraphBuildResult, root: &Path) -> String {
    if let Some(node) = result.graph.node(file_id) {
        return node.path.as_str().to_owned();
    }
    let raw = file_id.resolve(&result.interner).to_string();
    let abs = std::path::PathBuf::from(&raw);
    abs.strip_prefix(root)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or(raw)
}
```

- [ ] **Step 4: Update `src/lib.rs`**

Add to `crates/cli_inspect/src/lib.rs`:

```rust
pub mod traverse;
```

- [ ] **Step 5: Add dev-dependencies for traverse tests**

Update `crates/cli_inspect/Cargo.toml` `[dev-dependencies]`:

```toml
[dev-dependencies]
serde_json = "1"
soll-core = { path = "../core" }
soll-graph = { path = "../graph" }
soll-facts = { path = "../facts" }
soll-store = { path = "../store" }
soll-parser = { path = "../parser" }
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p soll-cli-inspect --test traverse_tests -v`
Expected: PASS

- [ ] **Step 7: Commit**

```bash
git add crates/cli_inspect/
git commit -m "feat(cli_inspect): BFS traversal in both directions with structural filtering"
```

---

### Task 4: Annotation extraction with display filtering

**Files:**
- Create: `crates/cli_inspect/src/annotate.rs`
- Modify: `crates/cli_inspect/src/lib.rs`
- Create: `crates/cli_inspect/tests/annotate_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/cli_inspect/tests/annotate_tests.rs`:

```rust
//! Tests for annotation extraction and display filtering.

use std::collections::HashMap;

use soll_cli_inspect::annotate::extract_annotations;
use soll_cli_inspect::output::DisplayFilter;
use soll_core::annotations::Annotations;

#[test]
fn extract_annotations_returns_json_stored_values() {
    let mut anns = Annotations::new();
    anns.set_json("barrel", &serde_json::json!({"hasStarExport": true}));

    let map = extract_annotations(&anns, &DisplayFilter::All);
    assert_eq!(map["barrel"], serde_json::json!({"hasStarExport": true}));
}

#[test]
fn extract_annotations_skips_non_json_postcard_values() {
    let mut anns = Annotations::new();
    // Store a value via postcard that can't round-trip through serde_json::Value.
    // A simple bool does round-trip, so use set_json for the one that should appear
    // and set (postcard) for a struct that might not.
    anns.set_json("visible", &serde_json::json!("hello"));

    let map = extract_annotations(&anns, &DisplayFilter::All);
    assert!(map.contains_key("visible"));
}

#[test]
fn extract_annotations_hide_filter_removes_specified_keys() {
    let mut anns = Annotations::new();
    anns.set_json("barrel", &serde_json::json!(true));
    anns.set_json("gha", &serde_json::json!({"job": "build"}));

    let filter = DisplayFilter::Hide(vec!["barrel".to_string()]);
    let map = extract_annotations(&anns, &filter);

    assert!(!map.contains_key("barrel"), "barrel must be hidden");
    assert!(map.contains_key("gha"), "gha must be visible");
}

#[test]
fn extract_annotations_show_filter_keeps_only_specified_keys() {
    let mut anns = Annotations::new();
    anns.set_json("barrel", &serde_json::json!(true));
    anns.set_json("gha", &serde_json::json!({"job": "build"}));
    anns.set_json("other", &serde_json::json!("x"));

    let filter = DisplayFilter::Show(vec!["barrel".to_string(), "gha".to_string()]);
    let map = extract_annotations(&anns, &filter);

    assert!(map.contains_key("barrel"));
    assert!(map.contains_key("gha"));
    assert!(!map.contains_key("other"), "other must be hidden by show filter");
}

#[test]
fn extract_annotations_empty_bag_returns_empty_map() {
    let anns = Annotations::new();
    let map = extract_annotations(&anns, &DisplayFilter::All);
    assert!(map.is_empty());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-cli-inspect --test annotate_tests -v`
Expected: FAIL (module `annotate` does not exist)

- [ ] **Step 3: Implement `src/annotate.rs`**

Create `crates/cli_inspect/src/annotate.rs`:

```rust
//! Annotation extraction from graph nodes with display filtering.
//!
//! Converts the binary `Annotations` bag on a `FileNode` into a
//! `HashMap<String, serde_json::Value>` for JSON output, applying
//! display filters to control which keys appear. Follows the same
//! pattern as `annotations_for_file` in `soll-cli`.

use std::collections::HashMap;

use soll_core::annotations::Annotations;

use crate::output::DisplayFilter;

/// Extracts annotations from a node's annotation bag as JSON values.
///
/// Iterates all raw entries, attempts `serde_json::from_slice` on each,
/// and includes entries that successfully deserialize. Applies the display
/// filter to control which keys appear in the result.
pub fn extract_annotations(
    annotations: &Annotations,
    filter: &DisplayFilter,
) -> HashMap<String, serde_json::Value> {
    let mut map = HashMap::new();
    for entry in annotations.raw_entries() {
        // Apply display filter before deserialization to skip work.
        if !should_include_key(&entry.key, filter) {
            continue;
        }
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&entry.value) {
            map.insert(entry.key.clone(), val);
        }
    }
    map
}

/// Tests whether an annotation key should be included given the display filter.
fn should_include_key(key: &str, filter: &DisplayFilter) -> bool {
    match filter {
        DisplayFilter::All => true,
        DisplayFilter::Hide(keys) => !keys.iter().any(|k| k == key),
        DisplayFilter::Show(keys) => keys.iter().any(|k| k == key),
    }
}
```

- [ ] **Step 4: Update `src/lib.rs`**

Add to `crates/cli_inspect/src/lib.rs`:

```rust
pub mod annotate;
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo nextest run -p soll-cli-inspect --test annotate_tests -v`
Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add crates/cli_inspect/
git commit -m "feat(cli_inspect): annotation extraction with display filtering"
```

---

### Task 5: Public `inspect()` API wiring traversal + annotations into `InspectData`

**Files:**
- Modify: `crates/cli_inspect/src/lib.rs`
- Create: `crates/cli_inspect/tests/inspect_api_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/cli_inspect/tests/inspect_api_tests.rs`:

```rust
//! Tests for the public inspect() API.

use std::path::Path;

use soll_cli_inspect::inspect;
use soll_cli_inspect::output::{DisplayFilter, InspectOptions, OutputFormat, StructuralFilter};
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use std::path::PathBuf;

fn build(fs: &MemoryFs, files: &[&str]) -> soll_graph::facts_pipeline::GraphBuildResult {
    let paths: Vec<PathBuf> = files.iter().map(|s| PathBuf::from(s)).collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &paths,
        root: Path::new("/p"),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    result
}

fn default_options() -> InspectOptions {
    InspectOptions::default()
}

#[test]
fn inspect_returns_data_for_known_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let options = default_options();
    let (data, errors) = inspect("src/a.ts", Path::new("/p"), &result, &options);

    assert!(errors.is_empty());
    let data = data.expect("must have data");
    assert_eq!(data.root, "src/a.ts");
    assert_eq!(data.node_count, 1);
    assert_eq!(data.edge_count, 0);
}

#[test]
fn inspect_returns_error_for_unknown_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let options = default_options();
    let (data, errors) = inspect("src/missing.ts", Path::new("/p"), &result, &options);

    assert!(data.is_none());
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "FILE_NOT_FOUND");
}

#[test]
fn inspect_transitive_chain_returns_all_nodes_and_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';\nexport const b = a;");
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);
    let options = default_options();
    let (data, errors) = inspect("src/b.ts", Path::new("/p"), &result, &options);

    assert!(errors.is_empty());
    let data = data.expect("must have data");
    assert_eq!(data.root, "src/b.ts");
    assert_eq!(data.node_count, 3);
    assert!(data.edge_count >= 2, "must have at least 2 edges (b->a, c->b)");

    let paths: Vec<&str> = data.nodes.iter().map(|n| n.path.as_str()).collect();
    assert!(paths.contains(&"src/a.ts"));
    assert!(paths.contains(&"src/b.ts"));
    assert!(paths.contains(&"src/c.ts"));
}

#[test]
fn inspect_applies_display_filter_to_annotations() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    fs.add_file("/p/src/index.ts", "export { x } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);
    let options = InspectOptions {
        display_filter: DisplayFilter::Hide(vec!["barrel".to_string()]),
        ..Default::default()
    };
    let (data, _) = inspect("src/index.ts", Path::new("/p"), &result, &options);
    let data = data.expect("must have data");

    // index.ts is a barrel, but the barrel annotation should be hidden
    for node in &data.nodes {
        assert!(
            !node.annotations.contains_key("barrel"),
            "barrel annotation must be hidden for {}",
            node.path
        );
    }
}

#[test]
fn inspect_applies_structural_filter() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/types.ts", "export type Foo = string;");
    fs.add_file("/p/src/a.ts", "import type { Foo } from './types';\nexport const a: Foo = 'x';");

    let result = build(&fs, &["/p/src/types.ts", "/p/src/a.ts"]);
    let options = InspectOptions {
        structural_filter: StructuralFilter::Exclude(vec![
            soll_cli_inspect::output::FilterPredicate {
                field: "kind".to_string(),
                value: "TypeOnly".to_string(),
            },
        ]),
        ..Default::default()
    };
    let (data, _) = inspect("src/a.ts", Path::new("/p"), &result, &options);
    let data = data.expect("must have data");

    let paths: Vec<&str> = data.nodes.iter().map(|n| n.path.as_str()).collect();
    assert!(!paths.contains(&"src/types.ts"), "type-only dep must be pruned");
}

#[test]
fn inspect_data_serializes_correctly() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let options = default_options();
    let (data, errors) = inspect("src/a.ts", Path::new("/p"), &result, &options);

    assert!(errors.is_empty());
    let data = data.expect("must have data");
    let json = serde_json::to_value(&data).expect("must serialize");

    assert_eq!(json["root"], "src/a.ts");
    assert!(json["nodes"].is_array());
    assert!(json["edges"].is_array());
    assert!(json["nodeCount"].is_number());
    assert!(json["edgeCount"].is_number());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-cli-inspect --test inspect_api_tests -v`
Expected: FAIL (`inspect` function does not exist)

- [ ] **Step 3: Implement `inspect()` in `src/lib.rs`**

Update `crates/cli_inspect/src/lib.rs`:

```rust
//! Inspect pipeline for the `soll inspect` sub-command.
//!
//! Computes the full transitive closure of both dependencies and dependents
//! for a given file, surfaces all node annotations, and supports both JSON
//! and SVG output with display and structural filtering.

use std::path::Path;

use soll_graph::facts_pipeline::GraphBuildResult;

pub mod annotate;
pub mod filter;
pub mod output;
pub mod traverse;

use annotate::extract_annotations;
use output::{InspectData, InspectEdge, InspectNode, InspectOptions};

/// Structured error entry for the inspect pipeline.
///
/// Mirrors the `CliError` shape from `soll-cli` so the CLI can convert
/// directly. Defined here to avoid a circular dependency (cli depends on
/// cli_inspect, so cli_inspect cannot depend on cli).
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectError {
    /// Machine-readable error code (e.g. `"FILE_NOT_FOUND"`).
    pub code: String,
    /// Human-readable description of the error.
    pub message: String,
    /// Source file the error originates from, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Line number within `file`, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Column number within `file`, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    /// Optional actionable hint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}

/// Inspects a file and returns its full transitive subgraph.
///
/// Performs BFS in both directions (imports and imported_by) from the target
/// file, collecting all reachable nodes and edges. Structural filters are
/// applied during traversal; display filters are applied when extracting
/// node annotations.
///
/// Returns `(None, errors)` if the file is not found in the graph.
pub fn inspect(
    file_path: &str,
    root: &Path,
    result: &GraphBuildResult,
    options: &InspectOptions,
) -> (Option<InspectData>, Vec<InspectError>) {
    let subgraph = match traverse::traverse(file_path, root, result, &options.structural_filter) {
        Some(sg) => sg,
        None => {
            return (
                None,
                vec![InspectError {
                    code: "FILE_NOT_FOUND".to_string(),
                    message: format!("file not found in graph: {file_path}"),
                    file: Some(file_path.to_string()),
                    line: None,
                    column: None,
                    help: None,
                }],
            );
        }
    };

    // Convert traversal nodes to output nodes with annotations.
    let nodes: Vec<InspectNode> = subgraph
        .nodes
        .iter()
        .map(|(path, file_id)| {
            let annotations = result
                .graph
                .node(*file_id)
                .map(|node| extract_annotations(&node.annotations, &options.display_filter))
                .unwrap_or_default();
            InspectNode {
                path: path.clone(),
                annotations,
            }
        })
        .collect();

    // Convert traversal edges to output edges.
    let edges: Vec<InspectEdge> = subgraph
        .edges
        .iter()
        .map(|(_from_id, from_path, to_path, kind_str, is_type_only, symbols)| InspectEdge {
            from: from_path.clone(),
            to: to_path.clone(),
            kind: kind_str.clone(),
            is_type_only: *is_type_only,
            symbols: symbols.clone(),
        })
        .collect();

    let node_count = nodes.len();
    let edge_count = edges.len();

    (
        Some(InspectData {
            root: file_path.to_string(),
            nodes,
            edges,
            node_count,
            edge_count,
        }),
        vec![],
    )
}
```

- [ ] **Step 4: Verify no new dependencies needed**

`crates/cli_inspect/Cargo.toml` already has all required dependencies from Task 1.

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo nextest run -p soll-cli-inspect --test inspect_api_tests -v`
Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add crates/cli_inspect/
git commit -m "feat(cli_inspect): public inspect() API wiring traversal and annotations"
```

---

### Task 6: Wire CLI to delegate to `cli_inspect`

**Files:**
- Modify: `crates/cli/Cargo.toml`
- Modify: `crates/cli/src/main.rs`
- Modify: `crates/cli/src/lib.rs`
- Modify: `crates/cli/tests/inspect_cli_tests.rs`

- [ ] **Step 1: Write/update the failing tests**

Update `crates/cli/tests/inspect_cli_tests.rs` to use the new API. Replace the entire file:

```rust
//! Integration tests for the `soll inspect` sub-command.
//!
//! Tests the new transitive inspect API from `soll_cli_inspect`.

use std::path::{Path, PathBuf};

use soll_cli_inspect::inspect;
use soll_cli_inspect::output::InspectOptions;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;

fn build(fs: &MemoryFs, files: &[&str]) -> soll_graph::facts_pipeline::GraphBuildResult {
    let paths: Vec<PathBuf> = files.iter().map(|s| PathBuf::from(s)).collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &paths,
        root: Path::new("/p"),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    result
}

fn default_options() -> InspectOptions {
    InspectOptions::default()
}

#[test]
fn inspect_cli_unknown_file_returns_file_not_found_error() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let (data, errors) = inspect("src/missing.ts", Path::new("/p"), &result, &default_options());

    assert!(data.is_none());
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "FILE_NOT_FOUND");
}

#[test]
fn inspect_cli_known_file_returns_ok_with_data() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let (data, errors) = inspect("src/a.ts", Path::new("/p"), &result, &default_options());

    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    assert_eq!(data.root, "src/a.ts");
}

#[test]
fn inspect_cli_transitive_finds_full_chain() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';\nexport const b = a;");
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);
    let (data, errors) = inspect("src/b.ts", Path::new("/p"), &result, &default_options());

    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    let paths: Vec<&str> = data.nodes.iter().map(|n| n.path.as_str()).collect();
    assert!(paths.contains(&"src/a.ts"));
    assert!(paths.contains(&"src/b.ts"));
    assert!(paths.contains(&"src/c.ts"));
}

#[test]
fn inspect_cli_edge_carries_symbols() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const foo = 1;");
    fs.add_file("/p/src/b.ts", "import { foo } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);
    let (data, _) = inspect("src/b.ts", Path::new("/p"), &result, &default_options());

    let data = data.expect("data must be present");
    let edge_to_a = data.edges.iter().find(|e| e.to == "src/a.ts").expect("edge to a.ts");
    assert!(edge_to_a.symbols.contains(&"foo".to_string()));
}

#[test]
fn inspect_cli_error_for_file_not_found() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let (data, errors) = inspect("src/missing.ts", Path::new("/p"), &result, &default_options());

    assert!(data.is_none());
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "FILE_NOT_FOUND");
}
```

- [ ] **Step 2: Add `soll-cli-inspect` dependency to cli crate**

Update `crates/cli/Cargo.toml`:

```toml
soll-cli-inspect = { path = "../cli_inspect" }
```

Add to both `[dependencies]` and `[dev-dependencies]`.

- [ ] **Step 3: Update `run_inspect` in `main.rs`**

Replace the `inspect_file` call in `run_inspect()` with delegation to `soll_cli_inspect::inspect()`. Update `InspectArgs` to add the new CLI flags:

In `main.rs`, add to `InspectArgs`:

```rust
    /// Output format: json (default) or svg.
    #[arg(long, default_value = "json")]
    format: String,

    /// File path for SVG output. Defaults to stdout.
    #[arg(long)]
    output: Option<PathBuf>,

    /// Hide annotation keys from output (comma-separated, repeatable).
    #[arg(long)]
    hide: Vec<String>,

    /// Show only these annotation keys (comma-separated, repeatable).
    #[arg(long)]
    show: Vec<String>,

    /// Exclude edges matching predicate from traversal (repeatable, field=value).
    #[arg(long)]
    exclude: Vec<String>,

    /// Include only edges matching predicate in traversal (repeatable, field=value).
    #[arg(long)]
    include: Vec<String>,
```

Then update `run_inspect()` to construct `InspectOptions` and call `soll_cli_inspect::inspect()`:

```rust
fn run_inspect(args: InspectArgs) -> Result<(), i32> {
    // ... existing config/graph building code stays the same ...

    // Parse new CLI flags into InspectOptions.
    let format = match args.format.as_str() {
        "json" => soll_cli_inspect::output::OutputFormat::Json,
        "svg" => soll_cli_inspect::output::OutputFormat::Svg,
        other => {
            let response: CliResponse<soll_cli_inspect::output::InspectData> =
                CliResponse::err(vec![CliError {
                    code: "INVALID_FORMAT".to_string(),
                    message: format!("unknown format '{other}', expected 'json' or 'svg'"),
                    file: None, line: None, column: None, help: None,
                }]);
            response.print();
            return Err(1);
        }
    };

    let display_filter = if !args.hide.is_empty() && !args.show.is_empty() {
        let response: CliResponse<soll_cli_inspect::output::InspectData> =
            CliResponse::err(vec![CliError {
                code: "INVALID_ARGS".to_string(),
                message: "--hide and --show are mutually exclusive".to_string(),
                file: None, line: None, column: None, help: None,
            }]);
        response.print();
        return Err(1);
    } else if !args.hide.is_empty() {
        soll_cli_inspect::output::DisplayFilter::Hide(args.hide)
    } else if !args.show.is_empty() {
        soll_cli_inspect::output::DisplayFilter::Show(args.show)
    } else {
        soll_cli_inspect::output::DisplayFilter::All
    };

    let structural_filter = if !args.exclude.is_empty() && !args.include.is_empty() {
        let response: CliResponse<soll_cli_inspect::output::InspectData> =
            CliResponse::err(vec![CliError {
                code: "INVALID_ARGS".to_string(),
                message: "--exclude and --include are mutually exclusive".to_string(),
                file: None, line: None, column: None, help: None,
            }]);
        response.print();
        return Err(1);
    } else if !args.exclude.is_empty() {
        let predicates: Vec<_> = args.exclude.iter()
            .map(|s| soll_cli_inspect::filter::parse_predicate(s))
            .collect::<Result<_, _>>()
            .map_err(|e| {
                CliResponse::<soll_cli_inspect::output::InspectData>::err(vec![CliError {
                    code: "INVALID_PREDICATE".to_string(),
                    message: e, file: None, line: None, column: None, help: None,
                }]).print();
                1i32
            })?;
        soll_cli_inspect::output::StructuralFilter::Exclude(predicates)
    } else if !args.include.is_empty() {
        let predicates: Vec<_> = args.include.iter()
            .map(|s| soll_cli_inspect::filter::parse_predicate(s))
            .collect::<Result<_, _>>()
            .map_err(|e| {
                CliResponse::<soll_cli_inspect::output::InspectData>::err(vec![CliError {
                    code: "INVALID_PREDICATE".to_string(),
                    message: e, file: None, line: None, column: None, help: None,
                }]).print();
                1i32
            })?;
        soll_cli_inspect::output::StructuralFilter::Include(predicates)
    } else {
        soll_cli_inspect::output::StructuralFilter::All
    };

    let options = soll_cli_inspect::output::InspectOptions {
        format,
        output_path: args.output,
        display_filter,
        structural_filter,
    };

    let file_str = args.file.to_string_lossy();
    let (data, inspect_errors) = soll_cli_inspect::inspect(&file_str, &cwd, &graph_input.result, &options);

    // Convert InspectError → CliError at the boundary.
    let mut errors: Vec<CliError> = inspect_errors
        .into_iter()
        .map(|e| CliError {
            code: e.code,
            message: e.message,
            file: e.file,
            line: e.line,
            column: e.column,
            help: e.help,
        })
        .collect();

    // ... existing diagnostic merging and response printing ...
}
```

- [ ] **Step 4: Remove old `inspect` module from `lib.rs`**

In `crates/cli/src/lib.rs`, remove `pub mod inspect;`. Delete `crates/cli/src/inspect.rs`.

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo nextest run -p soll-cli --test inspect_cli_tests -v`
Expected: PASS

Run: `cargo xtask verify`
Expected: PASS (all existing tests still green)

- [ ] **Step 6: Commit**

```bash
git add crates/cli/ crates/cli_inspect/
git commit -m "refactor(cli): delegate inspect to soll-cli-inspect crate"
```

---

### Task 7: SVG rendering with tree layout

**Files:**
- Create: `crates/cli_inspect/src/svg.rs`
- Modify: `crates/cli_inspect/src/lib.rs`
- Modify: `crates/cli_inspect/Cargo.toml`
- Create: `crates/cli_inspect/tests/svg_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/cli_inspect/tests/svg_tests.rs`:

```rust
//! Tests for SVG rendering of inspect results.

use soll_cli_inspect::output::{InspectData, InspectEdge, InspectNode};
use soll_cli_inspect::svg::render_svg;
use std::collections::HashMap;

fn sample_data() -> InspectData {
    InspectData {
        root: "src/b.ts".to_string(),
        nodes: vec![
            InspectNode {
                path: "src/a.ts".to_string(),
                annotations: HashMap::new(),
            },
            InspectNode {
                path: "src/b.ts".to_string(),
                annotations: {
                    let mut m = HashMap::new();
                    m.insert("barrel".to_string(), serde_json::json!({"hasStarExport": false}));
                    m
                },
            },
            InspectNode {
                path: "src/c.ts".to_string(),
                annotations: HashMap::new(),
            },
        ],
        edges: vec![
            InspectEdge {
                from: "src/b.ts".to_string(),
                to: "src/a.ts".to_string(),
                kind: "Resolved".to_string(),
                is_type_only: false,
                symbols: vec!["foo".to_string()],
            },
            InspectEdge {
                from: "src/c.ts".to_string(),
                to: "src/b.ts".to_string(),
                kind: "Resolved".to_string(),
                is_type_only: false,
                symbols: vec!["bar".to_string()],
            },
        ],
        node_count: 3,
        edge_count: 2,
    }
}

#[test]
fn render_svg_produces_valid_svg_document() {
    let svg = render_svg(&sample_data());
    assert!(svg.starts_with("<svg"), "must start with <svg tag");
    assert!(svg.contains("</svg>"), "must end with closing svg tag");
}

#[test]
fn render_svg_contains_all_node_paths() {
    let svg = render_svg(&sample_data());
    assert!(svg.contains("src/a.ts"), "must contain node a.ts");
    assert!(svg.contains("src/b.ts"), "must contain node b.ts");
    assert!(svg.contains("src/c.ts"), "must contain node c.ts");
}

#[test]
fn render_svg_root_node_has_distinct_style() {
    let svg = render_svg(&sample_data());
    // Root node should have a different stroke width or fill
    // Look for the root node's rectangle with a distinctive attribute
    assert!(
        svg.contains("stroke-width=\"3\"") || svg.contains("stroke-width=\"2\""),
        "root node must have a thicker border"
    );
}

#[test]
fn render_svg_contains_edge_lines() {
    let svg = render_svg(&sample_data());
    // Edges rendered as line or path elements
    assert!(
        svg.contains("<line") || svg.contains("<path"),
        "must contain edge lines"
    );
}

#[test]
fn render_svg_contains_annotation_text() {
    let svg = render_svg(&sample_data());
    // b.ts has barrel annotation, should appear as text
    assert!(svg.contains("barrel"), "must contain barrel annotation text");
}

#[test]
fn render_svg_single_node_graph() {
    let data = InspectData {
        root: "src/a.ts".to_string(),
        nodes: vec![InspectNode {
            path: "src/a.ts".to_string(),
            annotations: HashMap::new(),
        }],
        edges: vec![],
        node_count: 1,
        edge_count: 0,
    };
    let svg = render_svg(&data);
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("src/a.ts"));
}

#[test]
fn render_svg_cross_reference_edges_are_dashed() {
    // Diamond: b->a, c->a, d->b, d->c
    // From d's perspective, a is reachable via two paths
    let data = InspectData {
        root: "src/d.ts".to_string(),
        nodes: vec![
            InspectNode { path: "src/a.ts".to_string(), annotations: HashMap::new() },
            InspectNode { path: "src/b.ts".to_string(), annotations: HashMap::new() },
            InspectNode { path: "src/c.ts".to_string(), annotations: HashMap::new() },
            InspectNode { path: "src/d.ts".to_string(), annotations: HashMap::new() },
        ],
        edges: vec![
            InspectEdge { from: "src/d.ts".to_string(), to: "src/b.ts".to_string(), kind: "Resolved".to_string(), is_type_only: false, symbols: vec![] },
            InspectEdge { from: "src/d.ts".to_string(), to: "src/c.ts".to_string(), kind: "Resolved".to_string(), is_type_only: false, symbols: vec![] },
            InspectEdge { from: "src/b.ts".to_string(), to: "src/a.ts".to_string(), kind: "Resolved".to_string(), is_type_only: false, symbols: vec![] },
            InspectEdge { from: "src/c.ts".to_string(), to: "src/a.ts".to_string(), kind: "Resolved".to_string(), is_type_only: false, symbols: vec![] },
        ],
        node_count: 4,
        edge_count: 4,
    };
    let svg = render_svg(&data);
    // One of the edges to a.ts should be dashed (cross-reference)
    assert!(svg.contains("stroke-dasharray"), "cross-reference edge must be dashed");
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-cli-inspect --test svg_tests -v`
Expected: FAIL (module `svg` does not exist)

- [ ] **Step 3: Add SVG dependency**

Update `crates/cli_inspect/Cargo.toml`:

```toml
[dependencies]
soll-core = { path = "../core" }
soll-graph = { path = "../graph" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
svg = "0.18"
```

- [ ] **Step 4: Implement `src/svg.rs`**

Create `crates/cli_inspect/src/svg.rs`:

```rust
//! SVG rendering of the inspect subgraph.
//!
//! Converts an [`InspectData`] into a self-contained SVG document using a
//! simple tree layout. The inspected file is the root, dependencies extend
//! downward, and dependents extend upward. DAG edges that are not part of
//! the spanning tree are rendered as dashed cross-reference lines.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::output::{InspectData, InspectEdge};

/// Layout constants for SVG rendering.
const NODE_WIDTH: f64 = 220.0;
const NODE_HEIGHT: f64 = 40.0;
const ANNOTATION_LINE_HEIGHT: f64 = 14.0;
const H_GAP: f64 = 40.0;
const V_GAP: f64 = 60.0;
const FONT_SIZE: f64 = 12.0;
const PADDING: f64 = 20.0;

/// A positioned node in the layout.
struct LayoutNode {
    path: String,
    x: f64,
    y: f64,
    height: f64,
    annotations: Vec<String>,
    is_root: bool,
}

/// Renders the inspect result as a self-contained SVG string.
///
/// Layout: root at center, dependencies below, dependents above.
/// Uses a simple BFS-based tree layout. Cross-reference edges (DAG edges
/// not in the spanning tree) are rendered as dashed lines.
pub fn render_svg(data: &InspectData) -> String {
    if data.nodes.is_empty() {
        return "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_string();
    }

    // Build adjacency from edges.
    let mut forward: HashMap<&str, Vec<&str>> = HashMap::new(); // imports: from -> [to]
    let mut reverse: HashMap<&str, Vec<&str>> = HashMap::new(); // imported_by: to -> [from]
    for edge in &data.edges {
        forward.entry(edge.from.as_str()).or_default().push(edge.to.as_str());
        reverse.entry(edge.to.as_str()).or_default().push(edge.from.as_str());
    }

    // Build annotation text for each node.
    let node_annotations: HashMap<&str, Vec<String>> = data
        .nodes
        .iter()
        .map(|n| {
            let ann_lines: Vec<String> = n
                .annotations
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect();
            (n.path.as_str(), ann_lines)
        })
        .collect();

    // BFS to build dependency tree (downward from root).
    let dep_tree = bfs_tree(&data.root, &forward);
    // BFS to build dependent tree (upward from root).
    let dependent_tree = bfs_tree(&data.root, &reverse);

    // Compute tree positions.
    let dep_levels = compute_levels(&data.root, &dep_tree);
    let dependent_levels = compute_levels(&data.root, &dependent_tree);

    // Assign x/y coordinates. Root at (0, 0). Dependencies go down, dependents go up.
    let mut positions: HashMap<&str, (f64, f64)> = HashMap::new();
    let mut layout_nodes: Vec<LayoutNode> = Vec::new();

    // Layout dependencies (downward).
    layout_levels(&dep_levels, &node_annotations, &data.root, 1.0, &mut positions, &mut layout_nodes);
    // Layout dependents (upward).
    layout_levels(&dependent_levels, &node_annotations, &data.root, -1.0, &mut positions, &mut layout_nodes);

    // Add root node if not already placed.
    if !positions.contains_key(data.root.as_str()) {
        let ann = node_annotations.get(data.root.as_str()).cloned().unwrap_or_default();
        let height = NODE_HEIGHT + ann.len() as f64 * ANNOTATION_LINE_HEIGHT;
        positions.insert(data.root.as_str(), (0.0, 0.0));
        layout_nodes.push(LayoutNode {
            path: data.root.clone(),
            x: 0.0,
            y: 0.0,
            height,
            annotations: ann,
            is_root: true,
        });
    }

    // Determine which edges are tree edges vs cross-references.
    let mut tree_edges: HashSet<(&str, &str)> = HashSet::new();
    for (parent, children) in &dep_tree {
        for child in children {
            tree_edges.insert((parent, child));
        }
    }
    for (parent, children) in &dependent_tree {
        for child in children {
            tree_edges.insert((child, parent)); // reversed: child imports parent
        }
    }

    // Compute bounding box.
    let min_x = layout_nodes.iter().map(|n| n.x).fold(f64::INFINITY, f64::min);
    let max_x = layout_nodes.iter().map(|n| n.x + NODE_WIDTH).fold(f64::NEG_INFINITY, f64::max);
    let min_y = layout_nodes.iter().map(|n| n.y).fold(f64::INFINITY, f64::min);
    let max_y = layout_nodes.iter().map(|n| n.y + n.height).fold(f64::NEG_INFINITY, f64::max);

    let width = (max_x - min_x) + PADDING * 2.0;
    let height = (max_y - min_y) + PADDING * 2.0;
    let offset_x = -min_x + PADDING;
    let offset_y = -min_y + PADDING;

    // Build SVG.
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\" style=\"font-family: monospace; font-size: {FONT_SIZE}px;\">\n"
    );

    // Render edges.
    for edge in &data.edges {
        let from_pos = positions.get(edge.from.as_str());
        let to_pos = positions.get(edge.to.as_str());
        if let (Some(&(fx, fy)), Some(&(tx, ty))) = (from_pos, to_pos) {
            let from_node = layout_nodes.iter().find(|n| n.path == edge.from);
            let from_h = from_node.map(|n| n.height).unwrap_or(NODE_HEIGHT);

            let x1 = fx + NODE_WIDTH / 2.0 + offset_x;
            let y1 = fy + from_h / 2.0 + offset_y;
            let x2 = tx + NODE_WIDTH / 2.0 + offset_x;
            let to_node = layout_nodes.iter().find(|n| n.path == edge.to);
            let to_h = to_node.map(|n| n.height).unwrap_or(NODE_HEIGHT);
            let y2 = ty + to_h / 2.0 + offset_y;

            let is_tree = tree_edges.contains(&(edge.from.as_str(), edge.to.as_str()));
            let dash = if is_tree { "" } else { " stroke-dasharray=\"5,5\"" };
            svg.push_str(&format!(
                "  <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" \
                 stroke=\"#666\"{dash} stroke-width=\"1\" />\n"
            ));
        }
    }

    // Render nodes.
    for node in &layout_nodes {
        let x = node.x + offset_x;
        let y = node.y + offset_y;
        let stroke_width = if node.is_root { 3 } else { 1 };
        let fill = if node.is_root { "#e8f0fe" } else { "#fff" };

        svg.push_str(&format!(
            "  <rect x=\"{x}\" y=\"{y}\" width=\"{NODE_WIDTH}\" height=\"{}\" \
             rx=\"4\" fill=\"{fill}\" stroke=\"#333\" stroke-width=\"{stroke_width}\" />\n",
            node.height
        ));

        // Path text.
        let text_x = x + 8.0;
        let text_y = y + NODE_HEIGHT / 2.0 + FONT_SIZE / 3.0;
        svg.push_str(&format!(
            "  <text x=\"{text_x}\" y=\"{text_y}\" fill=\"#333\">{}</text>\n",
            escape_xml(&node.path)
        ));

        // Annotation text.
        for (i, ann) in node.annotations.iter().enumerate() {
            let ann_y = y + NODE_HEIGHT + (i as f64 + 0.8) * ANNOTATION_LINE_HEIGHT;
            svg.push_str(&format!(
                "  <text x=\"{text_x}\" y=\"{ann_y}\" fill=\"#888\" font-size=\"10\">{}</text>\n",
                escape_xml(ann)
            ));
        }
    }

    svg.push_str("</svg>");
    svg
}

/// BFS to build a tree (parent -> children mapping) from an adjacency list.
fn bfs_tree<'a>(root: &'a str, adj: &HashMap<&'a str, Vec<&'a str>>) -> HashMap<&'a str, Vec<&'a str>> {
    let mut tree: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut visited: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&str> = VecDeque::new();

    visited.insert(root);
    queue.push_back(root);

    while let Some(current) = queue.pop_front() {
        if let Some(neighbors) = adj.get(current) {
            for &neighbor in neighbors {
                if visited.insert(neighbor) {
                    tree.entry(current).or_default().push(neighbor);
                    queue.push_back(neighbor);
                }
            }
        }
    }
    tree
}

/// Computes BFS levels (distance from root) for tree nodes.
fn compute_levels<'a>(root: &'a str, tree: &HashMap<&'a str, Vec<&'a str>>) -> Vec<Vec<&'a str>> {
    let mut levels: Vec<Vec<&str>> = vec![vec![root]];
    let mut visited: HashSet<&str> = HashSet::new();
    visited.insert(root);

    loop {
        let current_level = levels.last().expect("levels must not be empty");
        let mut next_level = Vec::new();
        for &node in current_level {
            if let Some(children) = tree.get(node) {
                for &child in children {
                    if visited.insert(child) {
                        next_level.push(child);
                    }
                }
            }
        }
        if next_level.is_empty() {
            break;
        }
        levels.push(next_level);
    }
    levels
}

/// Assigns x/y coordinates to nodes in each level.
///
/// `y_direction` is 1.0 for downward (dependencies) or -1.0 for upward (dependents).
/// Skips the root level (index 0) to avoid double-placement.
fn layout_levels<'a>(
    levels: &[Vec<&'a str>],
    annotations: &HashMap<&str, Vec<String>>,
    root: &str,
    y_direction: f64,
    positions: &mut HashMap<&'a str, (f64, f64)>,
    layout_nodes: &mut Vec<LayoutNode>,
) {
    for (level_idx, level) in levels.iter().enumerate() {
        if level_idx == 0 {
            // Root handled separately.
            continue;
        }

        let total_width = level.len() as f64 * (NODE_WIDTH + H_GAP) - H_GAP;
        let start_x = -total_width / 2.0;

        for (i, &path) in level.iter().enumerate() {
            if positions.contains_key(path) {
                continue;
            }
            let x = start_x + i as f64 * (NODE_WIDTH + H_GAP);
            let y = y_direction * level_idx as f64 * (NODE_HEIGHT + V_GAP);
            let ann = annotations.get(path).cloned().unwrap_or_default();
            let height = NODE_HEIGHT + ann.len() as f64 * ANNOTATION_LINE_HEIGHT;

            positions.insert(path, (x, y));
            layout_nodes.push(LayoutNode {
                path: path.to_string(),
                x,
                y,
                height,
                annotations: ann,
                is_root: path == root,
            });
        }
    }
}

/// Escapes XML special characters in text content.
fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
```

- [ ] **Step 5: Update `src/lib.rs`**

Add to `crates/cli_inspect/src/lib.rs`:

```rust
pub mod svg;
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p soll-cli-inspect --test svg_tests -v`
Expected: PASS

- [ ] **Step 7: Commit**

```bash
git add crates/cli_inspect/
git commit -m "feat(cli_inspect): SVG rendering with tree layout and cross-reference edges"
```

---

### Task 8: Wire SVG output format in CLI

**Files:**
- Modify: `crates/cli/src/main.rs`
- Create: `crates/cli_inspect/tests/svg_cli_tests.rs`

- [ ] **Step 1: Write the failing test**

Create `crates/cli_inspect/tests/svg_cli_tests.rs`:

```rust
//! Tests for SVG output path through the inspect API.

use std::path::Path;

use soll_cli_inspect::inspect;
use soll_cli_inspect::output::{InspectOptions, OutputFormat, DisplayFilter, StructuralFilter};
use soll_cli_inspect::svg::render_svg;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use std::path::PathBuf;

fn build(fs: &MemoryFs, files: &[&str]) -> soll_graph::facts_pipeline::GraphBuildResult {
    let paths: Vec<PathBuf> = files.iter().map(|s| PathBuf::from(s)).collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &paths,
        root: Path::new("/p"),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    result
}

#[test]
fn svg_output_from_inspect_pipeline() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';\nexport const b = a;");
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);
    let options = InspectOptions {
        format: OutputFormat::Svg,
        ..Default::default()
    };

    let (data, errors) = inspect("src/b.ts", Path::new("/p"), &result, &options);
    assert!(errors.is_empty());
    let data = data.expect("must have data");

    let svg = render_svg(&data);
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("src/a.ts"));
    assert!(svg.contains("src/b.ts"));
    assert!(svg.contains("src/c.ts"));
}
```

- [ ] **Step 2: Run test to verify it passes (the pieces exist, just need wiring)**

Run: `cargo nextest run -p soll-cli-inspect --test svg_cli_tests -v`
Expected: PASS (all pieces already exist from Tasks 5 and 7)

- [ ] **Step 3: Update `run_inspect` in `main.rs` to handle SVG format**

In `run_inspect()`, after computing `(data, errors)`, add the SVG output path:

```rust
    match options.format {
        soll_cli_inspect::output::OutputFormat::Json => {
            if ok {
                CliResponse::ok(data, errors, timing).print();
            } else {
                CliResponse::<soll_cli_inspect::output::InspectData>::err(errors).print();
                return Err(1);
            }
        }
        soll_cli_inspect::output::OutputFormat::Svg => {
            if let Some(ref inspect_data) = data {
                let svg_output = soll_cli_inspect::svg::render_svg(inspect_data);
                if let Some(ref path) = options.output_path {
                    std::fs::write(path, &svg_output).map_err(|e| {
                        eprintln!("error: cannot write SVG to {}: {e}", path.display());
                        1i32
                    })?;
                } else {
                    print!("{svg_output}");
                }
            } else {
                // File not found — still print JSON error envelope.
                CliResponse::<soll_cli_inspect::output::InspectData>::err(errors).print();
                return Err(1);
            }
        }
    }
```

- [ ] **Step 4: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/cli/ crates/cli_inspect/
git commit -m "feat(cli): wire SVG output format for inspect command"
```

---

### Task 9: Final integration verification and cleanup

**Files:**
- Modify: `crates/cli_inspect/src/lib.rs` (if any missing re-exports)
- Verify all existing tests still pass

- [ ] **Step 1: Run full verification**

Run: `cargo xtask verify`
Expected: PASS (fmt, clippy, all tests)

- [ ] **Step 2: Run inspect on soll's own codebase**

Run: `cargo run --bin soll -- inspect crates/cli/src/main.rs --format json | head -100`
Expected: JSON output with transitive nodes and edges

Run: `cargo run --bin soll -- inspect crates/cli/src/main.rs --format svg --output /tmp/inspect.svg`
Expected: SVG file written

- [ ] **Step 3: Test filtering flags**

Run: `cargo run --bin soll -- inspect crates/cli/src/main.rs --format json --exclude kind=TypeOnly | head -50`
Expected: No TypeOnly edges in output

Run: `cargo run --bin soll -- inspect crates/cli/src/main.rs --format json --hide barrel | head -50`
Expected: No barrel annotation keys in nodes

- [ ] **Step 4: Commit any fixes**

```bash
git add -A
git commit -m "chore(cli_inspect): integration verification and cleanup"
```
