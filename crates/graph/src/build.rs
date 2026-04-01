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

use crate::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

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
                            kind: EdgeKind::Resolved,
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::path::PathBuf;

    use filescope_core::vfs::MemoryFs;
    use filescope_core::{Diagnostic, Interner, InternerExt};
    use filescope_resolver::types::{Resolve, ResolvedModule};

    use super::{is_test_file_path, GraphBuilder};

    /// Minimal resolver that maps specifier strings to paths using a lookup closure.
    struct FnResolver<F>(F)
    where
        F: Fn(&str) -> Option<PathBuf>;

    impl<F> Resolve for FnResolver<F>
    where
        F: Fn(&str) -> Option<PathBuf>,
    {
        fn resolve(
            &self,
            specifier: &str,
            _from_file: &Path,
            interner: &mut Interner,
            _vfs: &dyn filescope_core::vfs::Vfs,
        ) -> Result<ResolvedModule, Diagnostic> {
            match (self.0)(specifier) {
                Some(path) => {
                    let file_id = filescope_core::FileId::new(interner.intern_path(&path));
                    Ok(ResolvedModule::Source { file_id, path })
                }
                None => Ok(ResolvedModule::External {
                    package_name: specifier.to_string(),
                }),
            }
        }
    }

    // --- is_test_file_path ---

    #[test]
    fn test_file_dot_test_ts() {
        assert!(is_test_file_path(Path::new("src/foo.test.ts")));
    }

    #[test]
    fn test_file_dot_spec_ts() {
        assert!(is_test_file_path(Path::new("src/foo.spec.ts")));
    }

    #[test]
    fn test_file_dot_test_tsx() {
        assert!(is_test_file_path(Path::new("src/foo.test.tsx")));
    }

    #[test]
    fn test_file_dot_spec_tsx() {
        assert!(is_test_file_path(Path::new("src/foo.spec.tsx")));
    }

    #[test]
    fn test_file_under_tests_dir() {
        assert!(is_test_file_path(Path::new("src/__tests__/foo.ts")));
    }

    #[test]
    fn regular_ts_is_not_test_file() {
        assert!(!is_test_file_path(Path::new("src/foo.ts")));
    }

    #[test]
    fn regular_tsx_is_not_test_file() {
        assert!(!is_test_file_path(Path::new("src/foo.tsx")));
    }

    // --- re-export edges ---

    #[test]
    fn reexport_wildcard_creates_edge() {
        let mut fs = MemoryFs::new();
        fs.add_file("src/a.ts", "export * from './b';");
        fs.add_file("src/b.ts", "export const x = 1;");

        let resolver = FnResolver(|spec: &str| {
            if spec == "./b" {
                Some(PathBuf::from("src/b.ts"))
            } else {
                None
            }
        });

        let result = GraphBuilder::new().build(
            &[PathBuf::from("src/a.ts"), PathBuf::from("src/b.ts")],
            &resolver,
            &fs,
        );

        assert_eq!(
            result.graph.edge_count(),
            1,
            "wildcard re-export must create an edge"
        );
    }

    #[test]
    fn reexport_named_creates_edge() {
        let mut fs = MemoryFs::new();
        fs.add_file("src/a.ts", "export { x } from './b';");
        fs.add_file("src/b.ts", "export const x = 1;");

        let resolver = FnResolver(|spec: &str| {
            if spec == "./b" {
                Some(PathBuf::from("src/b.ts"))
            } else {
                None
            }
        });

        let result = GraphBuilder::new().build(
            &[PathBuf::from("src/a.ts"), PathBuf::from("src/b.ts")],
            &resolver,
            &fs,
        );

        assert_eq!(
            result.graph.edge_count(),
            1,
            "named re-export must create an edge"
        );
    }

    #[test]
    fn reexport_namespace_creates_edge() {
        let mut fs = MemoryFs::new();
        fs.add_file("src/a.ts", "export * as ns from './b';");
        fs.add_file("src/b.ts", "export const x = 1;");

        let resolver = FnResolver(|spec: &str| {
            if spec == "./b" {
                Some(PathBuf::from("src/b.ts"))
            } else {
                None
            }
        });

        let result = GraphBuilder::new().build(
            &[PathBuf::from("src/a.ts"), PathBuf::from("src/b.ts")],
            &resolver,
            &fs,
        );

        assert_eq!(
            result.graph.edge_count(),
            1,
            "namespace re-export must create an edge"
        );
    }

    #[test]
    fn tsx_file_parsed_without_error() {
        let mut fs = MemoryFs::new();
        fs.add_file(
            "src/comp.tsx",
            "import React from 'react';\nexport const A = () => <div/>;",
        );

        let resolver = FnResolver(|_spec: &str| None);

        let result = GraphBuilder::new().build(&[PathBuf::from("src/comp.tsx")], &resolver, &fs);

        // A .tsx file must be parsed as TSX (not plain TS) — no parse errors for JSX.
        assert!(
            result.diagnostics.diagnostics().is_empty(),
            "tsx file should parse without errors: {:?}",
            result.diagnostics.diagnostics()
        );
    }
}

/// Returns `true` if the file path matches common test file patterns.
///
/// Detects: `*.test.ts`, `*.spec.ts`, `*.test.tsx`, `*.spec.tsx`, and
/// files under `__tests__/` directories.
pub(crate) fn is_test_file_path(path: &Path) -> bool {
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
