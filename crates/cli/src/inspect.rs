//! Logic for the `filescope inspect <file>` sub-command.
//!
//! Exposes [`inspect_file`] as a pure function that takes a [`GraphBuildResult`]
//! and a target file path, and returns an [`InspectOutcome`] describing the
//! file's forward (imports) and reverse (importedBy) edges in the graph.
//!
//! The function is a separate module so it can be tested without the binary
//! entry point, using [`MemoryFs`]-backed graphs.

use std::path::Path;

use filescope_graph::facts_pipeline::GraphBuildResult;
use filescope_graph::types::EdgeKind;
use serde::Serialize;

// ── Output types ─────────────────────────────────────────────────────────────

/// A single edge in the inspect output.
///
/// Represents either a forward (imports) or reverse (importedBy) edge from
/// the perspective of the inspected file. The `path` is git-root-relative,
/// `kind` is the string form of [`EdgeKind`], and `symbols` lists the names
/// of any imported symbols (empty for file-level or side-effect edges).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectEdge {
    /// Git-root-relative path to the other end of the edge.
    pub path: String,
    /// String representation of the edge classification.
    ///
    /// One of: `"Resolved"`, `"Unresolved"`, `"TypeOnly"`, `"Dynamic"`,
    /// `"SideEffect"`.
    pub kind: String,
    /// Symbol names carried by this edge. Empty for file-level edges.
    pub symbols: Vec<String>,
}

/// The data payload returned for a successful inspect call.
///
/// Contains the file's path, its test-file classification, and its forward
/// and reverse edges in the import graph.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectData {
    /// Git-root-relative path of the inspected file.
    pub path: String,
    /// Whether the file is classified as a test file.
    pub is_test_file: bool,
    /// Forward edges: files this file imports.
    pub imports: Vec<InspectEdge>,
    /// Reverse edges: files that import this file.
    pub imported_by: Vec<InspectEdge>,
}

/// An error entry in the inspect response.
///
/// Modelled as a structured value so JSON consumers can match on `code`
/// without parsing the human-readable `message`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectError {
    /// Machine-readable error code (e.g. `"FILE_NOT_FOUND"`).
    pub code: String,
    /// Human-readable description of the error.
    pub message: String,
}

/// The top-level envelope returned by [`inspect_file`].
///
/// Mirrors the JSON envelope used across all CLI sub-commands:
/// `{ ok, data, errors }`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectOutcome {
    /// `true` when the file was found and data is populated.
    pub ok: bool,
    /// Populated on success; `None` when `ok` is false.
    pub data: Option<InspectData>,
    /// Non-empty when an error occurred (e.g. `FILE_NOT_FOUND`).
    pub errors: Vec<InspectError>,
}

// ── Core logic ───────────────────────────────────────────────────────────────

/// Normalises a path by resolving `.` and `..` components lexically.
///
/// Mirrors the logic in `MemoryFs::normalize` so that paths like
/// `/p/src/./a.ts` become `/p/src/a.ts`. Does not touch the filesystem.
fn normalize_path(path: &Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                parts.pop();
            }
            Component::CurDir => {}
            _ => parts.push(c.as_os_str().to_owned()),
        }
    }
    parts.iter().collect()
}

/// Strips the workspace root prefix from an absolute path string.
///
/// Normalises the input path first (resolves `.` and `..`) before stripping,
/// so that specifiers resolved via `probe_extensions` with intermediate `.`
/// components (e.g. `/p/src/./a.ts`) are returned as clean relative paths
/// (e.g. `src/a.ts`).
fn strip_root_prefix(raw: &str, root: &Path) -> String {
    let normalised = normalize_path(std::path::Path::new(raw));
    if let Ok(stripped) = normalised.strip_prefix(root) {
        return stripped.to_string_lossy().to_string();
    }
    normalised.to_string_lossy().to_string()
}

/// Converts an [`EdgeKind`] to its canonical display string.
///
/// Used to serialise edge kinds into the JSON output without requiring a
/// `Display` implementation on the foreign type.
fn edge_kind_str(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Resolved => "Resolved",
        EdgeKind::Unresolved => "Unresolved",
        EdgeKind::TypeOnly => "TypeOnly",
        EdgeKind::Dynamic => "Dynamic",
        EdgeKind::SideEffect => "SideEffect",
    }
}

/// Inspects a single file in a pre-built import graph.
///
/// Looks up `file_path` (git-root-relative) in `result.graph` and returns its
/// forward and reverse edges. If the file is not in the graph, returns an
/// [`InspectOutcome`] with `ok: false` and a `FILE_NOT_FOUND` error.
///
/// `root` is the workspace root used to strip absolute paths back to
/// git-root-relative paths in edge output.
pub fn inspect_file(file_path: &str, root: &Path, result: &GraphBuildResult) -> InspectOutcome {
    // Resolve the target file path to its canonical normalised absolute path.
    let abs_path = normalize_path(&root.join(file_path));

    // Look up the node by scanning all nodes for the one whose path matches
    // the canonical absolute path. This is more robust than interner lookup
    // because the interner may have stored the path under a non-normalised
    // form (e.g. `/p/src/./a.ts`) if it was first interned during specifier
    // resolution.
    let node = result
        .graph
        .nodes()
        .find(|n| normalize_path(&n.path) == abs_path);

    let node = match node {
        Some(n) => n,
        None => {
            return InspectOutcome {
                ok: false,
                data: None,
                errors: vec![InspectError {
                    code: "FILE_NOT_FOUND".to_string(),
                    message: format!("file not found in graph: {file_path}"),
                }],
            };
        }
    };

    let file_id = node.file_id;
    let is_test_file = node.is_test_file;

    // Collect forward edges (files this file imports).
    // Paths are resolved from the interner rather than from graph nodes so
    // that edges to un-normalised specifier paths (e.g. `/p/src/./a.ts`) are
    // still emitted. The node lookup is used only as a fallback for metadata.
    let imports = result
        .graph
        .imports(file_id)
        .iter()
        .map(|edge| {
            // Prefer the node path (canonical), fall back to interner string.
            let raw_path = if let Some(node) = result.graph.node(edge.to) {
                node.path.to_string_lossy().to_string()
            } else {
                edge.to.resolve(&result.interner).to_string()
            };
            let path = strip_root_prefix(&raw_path, root);
            let symbols: Vec<String> = edge
                .symbols
                .iter()
                .map(|sym| sym.resolve(&result.interner).to_string())
                .collect();
            InspectEdge {
                path,
                kind: edge_kind_str(edge.kind).to_string(),
                symbols,
            }
        })
        .collect();

    // Collect reverse edges (files that import this file).
    //
    // The `imported_by` reverse index is keyed by `edge.to` FileId. When
    // specifier resolution produces a non-normalised absolute path (e.g.
    // `/p/src/./a.ts`) the stored key differs from the canonical node FileId.
    // To avoid missing importers, we scan all nodes and collect every forward
    // edge whose normalised target path matches our canonical absolute path.
    let imported_by: Vec<InspectEdge> = result
        .graph
        .nodes()
        .flat_map(|from_node| {
            result
                .graph
                .imports(from_node.file_id)
                .iter()
                .filter(|edge| {
                    // Resolve the edge target path and normalise it.
                    let target_raw = if let Some(n) = result.graph.node(edge.to) {
                        n.path.clone()
                    } else {
                        std::path::PathBuf::from(edge.to.resolve(&result.interner))
                    };
                    normalize_path(&target_raw) == abs_path
                })
                .map(|edge| {
                    let raw_path = normalize_path(&from_node.path)
                        .to_string_lossy()
                        .to_string();
                    let path = strip_root_prefix(&raw_path, root);
                    let symbols: Vec<String> = edge
                        .symbols
                        .iter()
                        .map(|sym| sym.resolve(&result.interner).to_string())
                        .collect();
                    InspectEdge {
                        path,
                        kind: edge_kind_str(edge.kind).to_string(),
                        symbols,
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();

    InspectOutcome {
        ok: true,
        data: Some(InspectData {
            path: file_path.to_string(),
            is_test_file,
            imports,
            imported_by,
        }),
        errors: vec![],
    }
}
