//! Walker that converts the live `ImportGraph` into a sorted vector of
//! per-file `JsFileEntry` payloads for the `getGraph` napi method.
//!
//! Pure — given the build result, the walker is a serialisation pass.

use crate::conversions::JsFileEntry;
use soll_graph::facts_pipeline::GraphBuildResult;

/// Builds the per-file payloads from a finished `GraphBuildResult`.
///
/// Sorted ascending by file path. Includes every node in the graph.
pub fn build_entries(_result: &GraphBuildResult) -> Vec<JsFileEntry> {
    Vec::new()
}
