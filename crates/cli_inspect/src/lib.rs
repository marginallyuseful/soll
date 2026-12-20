//! Inspect pipeline for the `soll inspect` sub-command.
//!
//! Computes the transitive closure of both dependencies and dependents
//! for a given file, optionally limited to a depth. Surfaces all node
//! annotations, and supports JSON, SVG and paths output with display and
//! structural filtering.
//!
//! The main entry point is [`inspect()`], which wires together BFS traversal,
//! annotation extraction, and output type construction into a single call.

use std::path::Path;

use soll_graph::facts_pipeline::GraphBuildResult;

use crate::annotate::extract_annotations;
use crate::output::{InspectData, InspectEdge, InspectNode, InspectOptions};

pub mod annotate;
pub mod filter;
pub mod output;
pub mod paths;
pub mod svg;
pub mod traverse;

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
    /// Human-readable error description.
    pub message: String,
    /// Path of the file that caused the error, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Line number where the error occurred, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Column number where the error occurred, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    /// Suggested fix or additional context for the error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}

/// Runs the full inspect pipeline for a single file.
///
/// Performs BFS traversal in both directions (dependencies and dependents),
/// limited to `options.max_depth` edges when it is set,
/// extracts annotations for each discovered node, and assembles the result
/// into an [`InspectData`] payload. Structural filters are applied during
/// traversal (affecting graph shape), while display filters are applied
/// during annotation extraction (affecting visibility only).
///
/// Returns `(Some(data), [])` on success, or `(None, [error])` when the
/// requested file is not found in the graph.
pub fn inspect(
    file_path: &str,
    root: &Path,
    result: &GraphBuildResult,
    options: &InspectOptions,
) -> (Option<InspectData>, Vec<InspectError>) {
    let traversal = match traverse::traverse_with_depth(
        file_path,
        root,
        result,
        &options.structural_filter,
        options.max_depth,
    ) {
        Some(t) => t,
        None => {
            return (
                None,
                vec![InspectError {
                    code: "FILE_NOT_FOUND".to_string(),
                    message: format!("File '{file_path}' not found in the import graph"),
                    file: Some(file_path.to_string()),
                    line: None,
                    column: None,
                    help: Some(
                        "Ensure the file is included in the workspace and has been parsed"
                            .to_string(),
                    ),
                }],
            );
        }
    };

    let nodes: Vec<InspectNode> = traversal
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

    let edges: Vec<InspectEdge> = traversal
        .edges
        .iter()
        .map(
            |(_from_id, from_path, to_path, kind_str, is_type_only, symbols, raw_specifier)| {
                InspectEdge {
                    from: from_path.clone(),
                    to: to_path.clone(),
                    kind: kind_str.clone(),
                    is_type_only: *is_type_only,
                    symbols: symbols.clone(),
                    raw_specifier: raw_specifier.clone(),
                }
            },
        )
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
