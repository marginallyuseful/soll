//! Output types for the `soll inspect` sub-command.
//!
//! These types define the shape of both the JSON envelope returned by
//! `soll inspect` and the configuration options that control output format,
//! display filtering, and structural filtering. All serializable types use
//! `camelCase` field names to match the project-wide JSON contract.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// A single node in the inspect sub-graph.
///
/// Represents one source file that appears in the transitive closure of
/// the inspected root. Annotations carry per-file metadata discovered
/// during fact extraction (e.g. barrel-file markers, jest config flags).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InspectNode {
    /// Workspace-relative path of the source file.
    pub path: String,
    /// Arbitrary key-value annotations attached to this file during
    /// fact extraction. Keys are annotation names (e.g. `"barrel"`),
    /// values are structured JSON payloads whose schema varies by
    /// annotation type.
    pub annotations: HashMap<String, serde_json::Value>,
}

/// A directed edge in the inspect sub-graph.
///
/// Represents one import relationship between two files in the transitive
/// closure. The direction is `from -> to`, matching the import direction
/// (the file at `from` imports something from the file at `to`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InspectEdge {
    /// Workspace-relative path of the importing file.
    pub from: String,
    /// Workspace-relative path of the imported file.
    pub to: String,
    /// The resolution kind (e.g. `"Resolved"`, `"External"`).
    pub kind: String,
    /// Whether this import is type-only (`import type { Foo }`).
    pub is_type_only: bool,
    /// The named symbols imported across this edge. May be empty for
    /// namespace or side-effect imports.
    pub symbols: Vec<String>,
    /// The raw import specifier as written in source (e.g. `"./utils"`,
    /// `"@/utils"`). Absent on synthetic edges that were not produced by
    /// an import statement (e.g. test → vitest config). Serialized as
    /// `rawSpecifier` per the struct's `camelCase` rename.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_specifier: Option<String>,
}

/// The data payload returned by `soll inspect`.
///
/// Contains the full transitive sub-graph rooted at the inspected file,
/// including all nodes (with annotations), edges, and summary counts.
/// Serialized as the `data` field of the top-level JSON envelope.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InspectData {
    /// Workspace-relative path of the inspected root file.
    pub root: String,
    /// All files in the transitive closure (dependencies and dependents).
    pub nodes: Vec<InspectNode>,
    /// All import edges in the transitive closure.
    pub edges: Vec<InspectEdge>,
    /// Total number of nodes in the sub-graph.
    pub node_count: usize,
    /// Total number of edges in the sub-graph.
    pub edge_count: usize,
}

/// Controls the serialization format of inspect output.
///
/// Defaults to `Json`. The `Svg` variant renders a graph visualization. The
/// `Paths` variant prints one `import <path>` or `importer <path>` line per file.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum OutputFormat {
    /// Emit the inspect result as a JSON envelope (the default).
    #[default]
    Json,
    /// Emit the inspect result as an SVG graph visualization.
    Svg,
    /// Emit one `import <path>` or `importer <path>` line per file.
    Paths,
}

/// Options that control the inspect pipeline's output behavior.
///
/// Constructed from CLI arguments and passed into the inspect pipeline.
/// Every field has a sensible default so callers can use `Default::default()`
/// when no customization is needed.
#[derive(Debug, Clone, Default)]
pub struct InspectOptions {
    /// The output serialization format (JSON or SVG).
    pub format: OutputFormat,
    /// Optional path to write the output to instead of stdout.
    pub output_path: Option<PathBuf>,
    /// Controls which nodes are shown or hidden in the output.
    pub display_filter: DisplayFilter,
    /// Controls which nodes are structurally included or excluded
    /// before traversal, altering the sub-graph shape.
    pub structural_filter: StructuralFilter,
    /// Maximum number of edges to follow from the file in each direction.
    /// `None` follows the full transitive closure.
    pub max_depth: Option<usize>,
}

/// Controls node visibility in the inspect output.
///
/// Display filtering happens *after* graph traversal, so it only affects
/// what the user sees, not the sub-graph shape. Defaults to `All`
/// (show everything).
#[derive(Debug, Clone, Default, PartialEq)]
pub enum DisplayFilter {
    /// Show all nodes in the sub-graph (the default).
    #[default]
    All,
    /// Hide nodes whose paths match any of the given glob patterns.
    Hide(Vec<String>),
    /// Show only nodes whose paths match at least one of the given glob
    /// patterns; hide everything else.
    Show(Vec<String>),
}

/// Controls structural inclusion/exclusion before graph traversal.
///
/// Unlike `DisplayFilter`, structural filtering changes which edges are
/// followed during BFS, so it affects the sub-graph shape. Defaults to
/// `All` (no structural filtering).
#[derive(Debug, Clone, Default, PartialEq)]
pub enum StructuralFilter {
    /// Include all edges during traversal (the default).
    #[default]
    All,
    /// Exclude edges matching any of the given predicates.
    Exclude(Vec<FilterPredicate>),
    /// Include only edges matching at least one of the given predicates;
    /// exclude everything else.
    Include(Vec<FilterPredicate>),
}

/// A single predicate used by `StructuralFilter` to match edges.
///
/// Predicates are field-value pairs that match against edge properties.
/// For example, `{ field: "kind", value: "External" }` would match all
/// edges whose `kind` is `"External"`.
#[derive(Debug, Clone, PartialEq)]
pub struct FilterPredicate {
    /// The edge field to match against (e.g. `"kind"`, `"isTypeOnly"`).
    pub field: String,
    /// The value to compare with. String comparison is used; boolean
    /// fields should be specified as `"true"` or `"false"`.
    pub value: String,
}
