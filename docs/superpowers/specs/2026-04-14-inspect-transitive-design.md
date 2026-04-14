# Inspect: Transitive Graph Analysis, SVG Rendering, and Annotations

## Summary

Extend the `soll inspect` command to compute the full transitive closure of both dependencies and dependents, surface all existing metadata as annotations, support SVG graph rendering, and provide both display and structural filtering of annotations.

## New crate: `crates/cli_inspect/`

All inspect logic moves from `crates/cli/src/inspect.rs` into a dedicated `crates/cli_inspect/` crate. The main CLI crate delegates to it.

### Module structure

```
crates/cli_inspect/
  src/
    lib.rs          # Public API: inspect() entry point
    traverse.rs     # BFS in both directions, structural filtering
    annotate.rs     # Node annotation extraction, display filtering
    output.rs       # InspectData, InspectNode, InspectEdge types + JSON serialization
    svg.rs          # Tree layout, SVG rendering
    filter.rs       # Predicate parsing and matching (shared by structural + display filters)
  Cargo.toml
  README.md
```

### Dependencies

- `soll_core` — `FileId`, `Interner`, `Annotations`, `RootRelativePath`
- `soll_graph` — `ImportGraph`, `FileNode`, `FileEdge`, `EdgeKind`, `GraphBuildResult`
- `serde`, `serde_json` — serialization
- `svg` — SVG document generation
- `reingold-tilford` (or fallback: hand-rolled recursive layout) — tree coordinate computation

## CLI interface

```
soll inspect <file> [existing flags...]

New flags:
  --format json|svg        Output format (default: json)
  --output <path>          Write SVG to file (default: stdout)
  --hide <key>[,<key>...]  Hide annotation keys from display (display filter)
  --show <key>[,<key>...]  Show only these annotation keys (display filter)
  --exclude <predicate>    Prune edges from traversal (structural filter)
  --include <predicate>    Keep only matching edges in traversal (structural filter)
```

`--hide` and `--show` are mutually exclusive. `--exclude` and `--include` are mutually exclusive.

Predicate syntax: `<field>=<value>` (e.g. `kind=TypeOnly`, `kind=SideEffect`). Multiple predicates are repeatable flags.

For `--exclude`, an edge is skipped if it matches **any** predicate. For `--include`, an edge is followed only if it matches **all** predicates.

`--format` selects one output format per invocation (default: `json`).

## JSON output schema

Aligns with `affected`'s conventions: node shape matches `AffectedFileEntry` (`{ path, annotations }` where annotations is `HashMap<String, serde_json::Value>`), same `CliResponse<T>` envelope, same `nodeCount`/`edgeCount` summary stats.

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "properties": {
    "ok": { "type": "boolean" },
    "data": {
      "type": "object",
      "properties": {
        "root": {
          "type": "string",
          "description": "Git-root-relative path of the inspected file"
        },
        "nodes": {
          "type": "array",
          "items": {
            "type": "object",
            "properties": {
              "path": { "type": "string" },
              "annotations": {
                "type": "object",
                "additionalProperties": true,
                "description": "Same shape as AffectedFileEntry.annotations"
              }
            },
            "required": ["path", "annotations"]
          }
        },
        "edges": {
          "type": "array",
          "items": {
            "type": "object",
            "properties": {
              "from": { "type": "string", "description": "Git-root-relative source path" },
              "to": { "type": "string", "description": "Git-root-relative target path" },
              "kind": { "enum": ["Resolved", "Unresolved", "TypeOnly", "Dynamic", "SideEffect"] },
              "isTypeOnly": { "type": "boolean" },
              "symbols": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["from", "to", "kind", "isTypeOnly", "symbols"]
          }
        },
        "nodeCount": { "type": "integer" },
        "edgeCount": { "type": "integer" }
      },
      "required": ["root", "nodes", "edges", "nodeCount", "edgeCount"]
    },
    "errors": { "type": "array" },
    "timing": { "type": "object" }
  },
  "required": ["ok", "data", "errors", "timing"]
}
```

## Transitive traversal

BFS from the inspected file in both directions, collecting all reachable nodes and edges.

1. **Forward BFS** (dependencies): follow `imports(file_id)` edges recursively to find everything the file transitively depends on.
2. **Reverse BFS** (dependents): follow `imported_by(file_id)` edges recursively to find everything that transitively depends on the file.
3. **Union**: merge both sets. The root node appears once. Edges retain their direction.

**Structural filtering** applies during BFS — filtered edges are not traversed, so their transitive descendants are excluded (unless reachable via another unfiltered path).

**Cycle handling:** BFS uses a visited set, so cycles terminate naturally — each node is visited at most once.

**Deduplication:** A node reachable from both the forward and reverse BFS appears once in `nodes`. Edges between two nodes that appear in both directions are included once per actual edge in the graph.

**Performance:** BFS is O(V+E) on the reachable subgraph. No extra allocations beyond the visited set and output vecs.

## Annotation surfacing and filtering

### Surfacing

For every node in the traversal result, read `FileNode.annotations` and serialize each entry as a `serde_json::Value`. Reuses the same pattern as `affected.rs` — try JSON deserialization from the raw postcard/JSON bytes, skip entries that can't be deserialized.

For edges, the structured fields on `FileEdge` (`kind`, `isTypeOnly`, `symbols`) serve as the edge metadata. No separate annotation bag exists on edges.

### Display filtering (`--hide` / `--show`)

Operates on the serialized output, not the traversal. Affects which annotation keys appear in `node.annotations`:

- `--hide barrel` — emit all annotations except `barrel`
- `--show barrel,gha` — emit only `barrel` and `gha` keys

Display filtering applies only to node annotations. Edge fields (`kind`, `isTypeOnly`, `symbols`) are always present in JSON output and always shown in SVG labels — they are structural, not metadata.

Display filtering applies identically to both JSON and SVG output.

### Structural filtering (`--exclude` / `--include`)

Operates during BFS traversal. Predicates match against edge properties:

- `--exclude kind=TypeOnly` — BFS does not follow type-only edges
- `--exclude kind=SideEffect` — BFS skips side-effect imports
- `--include kind=Resolved` — BFS only follows resolved edges

Multiple predicates are repeatable flags. For `--exclude`, an edge is skipped if it matches **any** predicate. For `--include`, an edge is followed only if it matches **all** predicates.

## SVG rendering

### Layout

Simple rooted tree layout. Delegate to the `reingold-tilford` crate (trait-based API, computes x/y coordinates, single dependency on `smallvec`). If the crate proves unsuitable at implementation time, a simple recursive layout is straightforward to implement for trees.

### Two-subtree approach

1. Build a tree rooted at the inspected file with dependencies going downward.
2. Build a second tree rooted at the inspected file with dependents going upward.
3. The root node is shared — rendered once at the center, dependents above, dependencies below.

### DAG-to-tree conversion

The transitive subgraph is a DAG, not a tree. A node reachable via multiple paths appears once in the tree at its **shortest BFS distance** from the root. Subsequent paths to the same node are rendered as dashed edges pointing to the already-placed node (cross-references, not duplicated subtrees).

### Node rendering

- Rectangle with the file path as label.
- Annotation text below the path (controlled by display filtering — `--hide`/`--show` applies to SVG too).
- Root node visually distinct (thicker border or different fill).

### Edge rendering

- Solid lines for primary tree edges.
- Dashed lines for cross-reference edges (DAG edges not part of the spanning tree).
- Edge labels show `kind` and `symbols` (if not hidden by display filters).

### SVG output

- Written to stdout by default, or to a file with `--output <path>`.
- Uses the `svg` crate for SVG generation (builder pattern, well-maintained).
- Self-contained SVG — no external CSS or fonts. Monospace font for paths.

## Public API

Consumed by `crates/cli/`:

```rust
/// Full inspect result, ready to be wrapped in CliResponse.
pub fn inspect(
    file_path: &str,
    root: &Path,
    result: &GraphBuildResult,
    options: &InspectOptions,
) -> (Option<InspectData>, Vec<CliError>);

/// Render the inspect result as SVG.
pub fn render_svg(
    data: &InspectData,
    options: &InspectOptions,
) -> String;

pub struct InspectOptions {
    pub format: OutputFormat,        // Json | Svg
    pub output_path: Option<PathBuf>,
    pub display_filter: DisplayFilter,
    pub structural_filter: StructuralFilter,
}
```

The existing `InspectArgs` in `crates/cli/` gains the new flags. `run_inspect()` constructs `InspectOptions` from args, calls `cli_inspect::inspect()`, then either serializes JSON via `CliResponse` or calls `render_svg()` and writes to stdout/file.
