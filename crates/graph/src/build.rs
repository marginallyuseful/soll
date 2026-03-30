//! Graph construction from parsed imports and resolved file paths.
//!
//! The [`GraphBuilder`] consumes parser output (import/export statements) and
//! resolver output (resolved file paths) to populate an [`ImportGraph`] with
//! file nodes and directed edges.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use filescope_core::vfs::Vfs;
use filescope_core::{DiagnosticBag, FileId, Interner, InternerExt, SymbolId};
use filescope_parser::{parse_typescript, ExportKind, ParsedFile};
use filescope_resolver::types::{Resolve, ResolvedModule};

use crate::types::{FileEdge, FileNode, ImportGraph};

/// Builds an [`ImportGraph`] from a set of source files.
///
/// Parses each file, resolves each import specifier via the provided
/// resolver, then constructs forward and reverse edge indices. Test files
/// are detected by filename pattern (`*.test.ts`, `*.spec.ts`, `__tests__/`).
pub struct GraphBuilder {
    /// Shared string interner for file paths, symbols, and specifiers.
    interner: Interner,
    /// Accumulated diagnostics from parsing and resolution.
    diagnostics: DiagnosticBag,
}

/// The output of [`GraphBuilder::build`]: the fully constructed graph plus
/// all intermediate data needed for downstream analysis.
pub struct GraphBuildResult {
    /// The constructed import graph with forward and reverse indices.
    pub graph: ImportGraph,
    /// All parsed files keyed by their interned file id.
    pub parsed_files: HashMap<FileId, ParsedFile>,
    /// Any diagnostics produced during parsing or resolution.
    pub diagnostics: DiagnosticBag,
    /// The interner containing all interned strings from this build.
    pub interner: Interner,
}

impl GraphBuilder {
    /// Creates a new builder with a fresh interner and empty diagnostics.
    pub fn new() -> Self {
        Self {
            interner: Interner::new(),
            diagnostics: DiagnosticBag::new(),
        }
    }

    /// Builds the import graph from a set of file paths.
    ///
    /// 1. Reads and parses each file with the TypeScript parser.
    /// 2. Resolves each import specifier via the provided resolver.
    /// 3. Adds file nodes and directed edges to the graph.
    /// 4. Detects test files by filename pattern.
    ///
    /// Unresolved imports produce diagnostics but do not halt the build.
    /// External imports (third-party packages) are skipped — only
    /// workspace-internal edges appear in the graph.
    pub fn build(
        mut self,
        files: &[PathBuf],
        resolver: &impl Resolve,
        vfs: &dyn Vfs,
    ) -> GraphBuildResult {
        let mut graph = ImportGraph::new();
        let mut parsed_files = HashMap::new();

        // Phase 1: Parse all files and register nodes.
        for file_path in files {
            let source = match vfs.read_to_string(file_path) {
                Ok(s) => s,
                Err(e) => {
                    self.diagnostics.push(filescope_core::Diagnostic::new(
                        filescope_core::ErrorCode::IoError,
                        format!("failed to read {}: {}", file_path.display(), e),
                    ));
                    continue;
                }
            };

            let file_id = FileId::new(self.interner.intern_path(file_path));

            let is_test_file = is_test_file_path(file_path);

            graph.add_node(FileNode {
                file_id,
                path: file_path.clone(),
                is_test_file,
            });

            let is_tsx = file_path.extension().is_some_and(|ext| ext == "tsx");

            let parsed = parse_typescript(
                &source,
                file_id,
                is_tsx,
                &mut self.interner,
                &mut self.diagnostics,
            );
            parsed_files.insert(file_id, parsed);
        }

        // Phase 2: Resolve imports and create edges.
        let file_ids: Vec<FileId> = parsed_files.keys().copied().collect();
        for file_id in file_ids {
            let parsed = &parsed_files[&file_id];
            let file_path = graph.node(file_id).unwrap().path.clone();

            // Collect edge descriptors before mutating self via the resolver.
            let edge_specs: Vec<(String, Vec<SymbolId>, bool)> = parsed
                .imports
                .iter()
                .map(|imp| {
                    let spec = self.interner.resolve(imp.specifier.0).to_string();
                    let syms: Vec<SymbolId> = imp.names.iter().map(|n| n.imported).collect();
                    (spec, syms, imp.is_type_only)
                })
                .chain(parsed.dynamic_imports.iter().map(|d| {
                    let spec = self.interner.resolve(d.specifier.0).to_string();
                    (spec, Vec::new(), false)
                }))
                .chain(parsed.exports.iter().filter_map(|exp| match &exp.kind {
                    ExportKind::ReExportNamed { source }
                    | ExportKind::ReExportWildcard { source }
                    | ExportKind::ReExportNamespace { source, .. } => {
                        let spec = self.interner.resolve(source.0).to_string();
                        Some((spec, Vec::new(), exp.is_type_only))
                    }
                    _ => None,
                }))
                .collect();

            for (specifier_str, symbols, is_type_only) in edge_specs.iter() {
                match resolver.resolve(specifier_str, &file_path, &mut self.interner, vfs) {
                    Ok(ResolvedModule::Source {
                        file_id: target, ..
                    }) => {
                        graph.add_edge(FileEdge {
                            from: file_id,
                            to: target,
                            symbols: symbols.to_vec(),
                            is_type_only: *is_type_only,
                        });
                    }
                    Ok(ResolvedModule::External { .. }) => {}
                    Err(diag) => {
                        self.diagnostics.push(diag);
                    }
                }
            }
        }

        GraphBuildResult {
            graph,
            parsed_files,
            diagnostics: self.diagnostics,
            interner: self.interner,
        }
    }
}

impl Default for GraphBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns `true` if the file path matches common test file patterns.
///
/// Detects: `*.test.ts`, `*.spec.ts`, `*.test.tsx`, `*.spec.tsx`, and
/// files under `__tests__/` directories.
fn is_test_file_path(path: &Path) -> bool {
    let path_str = path.to_string_lossy();

    // Check __tests__ directory
    if path_str.contains("__tests__") {
        return true;
    }

    // Check file suffixes
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();

    file_name.ends_with(".test.ts")
        || file_name.ends_with(".spec.ts")
        || file_name.ends_with(".test.tsx")
        || file_name.ends_with(".spec.tsx")
}
