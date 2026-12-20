//! `GeneratedFileCollector` — extracts `@soll-generated` headers from dist files
//! and annotates them with the parsed header data.
//!
//! This fact collector runs during fact extraction for files that match the
//! configured file patterns. It uses [`oversized_file_filter`] to opt into
//! processing files that exceed `MAX_PARSE_SIZE`, because dist files (bundled
//! output) are typically large but the header occupies only the first few KB.
//!
//! The collector writes a [`GeneratedHeaderAnnotation`] to the file's
//! `FileFact.annotations` bag. The enrichment reducer later reads this
//! annotation to determine staleness.
//!
//! [`oversized_file_filter`]: soll_facts::custom::traits::FactCollector::oversized_file_filter

use std::path::Path;

use serde::{Deserialize, Serialize};
use soll_core::category::Language;
use soll_core::{AnnotationKey, DiagnosticBag, Interner, TypeTag};
use soll_facts::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

use super::comment_syntax::CommentSyntax;
use super::config::GeneratedConfig;
use super::header::parse_header;
use super::reducer::GENERATED;

/// Typed annotation key for the parsed `@soll-generated` header on dist files.
///
/// Consumers (e.g. the enrichment reducer) look up this key on a file fact's
/// annotations to retrieve the [`GeneratedHeaderAnnotation`] for a dist file.
/// The [`TypeTag::GeneratedHeader`] discriminant prevents accidental
/// cross-type deserialization when reading cached annotation blobs.
pub const GENERATED_HEADER: AnnotationKey<GeneratedHeaderAnnotation> =
    AnnotationKey::new("generated_header", TypeTag::GeneratedHeader);

/// Serialized form of the `@soll-generated` header stored as a file fact annotation.
///
/// Written by [`GeneratedFileCollector`] during fact extraction and read by the
/// enrichment reducer when computing whether a dist file is stale. Two states
/// are possible:
///
/// - **Stamped**: `sources` is non-empty and `hash` is `Some`. The dist file
///   contains a complete header left by a previous `soll config generated --write`.
/// - **Unstamped**: `sources` is empty and `hash` is `None`. The dist file is
///   listed in the plugin config but has never been stamped (or the header was
///   manually removed). The reducer will treat this as stale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedHeaderAnnotation {
    /// Repository-relative source paths extracted from `@soll-source` lines,
    /// in the order they appear in the header.
    pub sources: Vec<String>,

    /// The hex string from the `@soll-hash` line, or `None` when the line is
    /// absent (either the file is unstamped or the hash line was omitted).
    pub hash: Option<String>,

    /// The shell command from the `@soll-command` line, or `None` when no
    /// command was recorded.  Used to tell users exactly how to regenerate a
    /// stale file.
    pub command: Option<String>,
}

impl soll_core::annotations::OrderedPayload for GeneratedHeaderAnnotation {}

/// Maximum number of bytes read from a dist file for header extraction.
///
/// Only the first 4 KB is needed because headers are always at the top of the
/// file. This keeps scanning minimal even for very large bundled dist files.
const HEADER_READ_LIMIT: usize = 4096;

/// Extracts `@soll-generated` headers from configured dist files during fact extraction.
///
/// Registered as a [`FactCollector`] by `GeneratedPlugin`. This collector:
/// 1. Matches dist files via [`oversized_file_filter`] (for large files) and
///    [`data_file_filter`] (for small files under the parse threshold).
/// 2. Reads the first 4 KB of `ctx.source` to extract the `@soll-generated` header.
/// 3. Writes a [`GeneratedHeaderAnnotation`] to the file's annotations.
///
/// Because dist files are typically bundled output exceeding `MAX_PARSE_SIZE`,
/// this collector opts into oversized file processing so the pipeline calls
/// `collect()` even for large files. The collector works from raw source text
/// only — it does not need an AST.
///
/// [`oversized_file_filter`]: FactCollector::oversized_file_filter
#[derive(Debug)]
pub struct GeneratedFileCollector {
    /// Plugin configuration holding the file patterns.
    config: GeneratedConfig,
    /// Pre-computed glob filter for matching dist file paths.
    dist_filter: FileFilter,
}

impl GeneratedFileCollector {
    /// Creates a new `GeneratedFileCollector` from the given plugin configuration.
    ///
    /// Builds a [`FileFilter::Glob`] from the configured file patterns so that
    /// only files matching a configured pattern are processed. If
    /// `config.files` is empty, the filter will match nothing.
    pub fn new(config: GeneratedConfig) -> Self {
        let dist_filter = FileFilter::Glob(config.files.clone());
        Self {
            config,
            dist_filter,
        }
    }
}

impl FactCollector for GeneratedFileCollector {
    /// Returns the human-readable collector name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "GeneratedFile"
    }

    /// Returns an empty language list — this collector works on dist files
    /// regardless of language classification.
    ///
    /// The collector is invoked via `oversized_file_filter` and `data_file_filter`
    /// rather than the language-based dispatch path.
    fn languages(&self) -> &[Language] {
        &[]
    }

    /// No AST is required — the collector works from raw source text only.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    fn writes_cross_file_annotations(&self) -> &[&'static str] {
        &[GENERATED_HEADER.name, GENERATED.name]
    }

    /// Returns the dist file glob filter for oversized file processing.
    ///
    /// This allows the collector to run on dist files that exceed `MAX_PARSE_SIZE`
    /// (the common case for bundled output). The pipeline will call `collect()`
    /// with `AstContext::None` and the full file content in `ctx.source`.
    fn oversized_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.dist_filter)
    }

    /// Returns the same dist file glob filter for normal-sized data file processing.
    ///
    /// Dist files that happen to be under `MAX_PARSE_SIZE` still need header
    /// extraction. Using `data_file_filter` ensures the pipeline calls `collect()`
    /// for small dist files too.
    fn data_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.dist_filter)
    }

    /// Extracts the `@soll-generated` header from the file's source content.
    ///
    /// Works for both oversized files (`AstContext::None`) and normal-sized files
    /// (`AstContext::Json` or any other variant) by reading directly from
    /// `ctx.source`. Only the first [`HEADER_READ_LIMIT`] bytes are scanned.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let mut output = CollectorOutput::default();

        // Verify the path matches a configured file pattern.
        let path_str = ctx.path.as_str();
        if !self.config.matches(path_str) {
            return output;
        }

        // Truncate to the header budget to avoid scanning large files.
        let header_region = if ctx.source.len() > HEADER_READ_LIMIT {
            &ctx.source[..HEADER_READ_LIMIT]
        } else {
            ctx.source
        };

        // Detect comment syntax from the file extension.
        let annotation = match CommentSyntax::for_path(Path::new(path_str)) {
            Some(syntax) => match parse_header(header_region, &syntax) {
                Some(parsed) => GeneratedHeaderAnnotation {
                    sources: parsed.sources,
                    hash: parsed.hash,
                    command: parsed.command,
                },
                None => GeneratedHeaderAnnotation {
                    sources: Vec::new(),
                    hash: None,
                    command: None,
                },
            },
            // Unknown extension — treat as unstamped.
            None => GeneratedHeaderAnnotation {
                sources: Vec::new(),
                hash: None,
                command: None,
            },
        };

        output.annotations.set(&GENERATED_HEADER, &annotation);
        output
    }
}

/// GraphReducer that creates import edges from generated dist files to their
/// source entrypoints as declared in `@soll-source` header lines. This makes
/// the affected-set BFS propagate source changes to generated files automatically.
///
/// The reducer reads entrypoints from the [`GeneratedHeaderAnnotation`] on each
/// graph node rather than from the config. For unstamped files (no header or no
/// sources), no edges are created.
///
/// This reducer handles only the edge creation. Header extraction is done by
/// [`GeneratedFileCollector`] during fact extraction.
#[derive(Debug)]
pub struct GeneratedEdgeReducer {
    /// Plugin configuration holding the file patterns.
    config: GeneratedConfig,
}

impl GeneratedEdgeReducer {
    /// Creates a new `GeneratedEdgeReducer` from the given plugin configuration.
    ///
    /// If `config.files` is empty the reducer's `reduce()` method returns
    /// immediately without touching the graph.
    pub fn new(config: GeneratedConfig) -> Self {
        Self { config }
    }
}

impl soll_graph::reducer::traits::GraphReducer for GeneratedEdgeReducer {
    /// Returns the human-readable reducer name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "GeneratedEdge"
    }

    /// Adds import edges from each generated dist file to its entrypoints.
    ///
    /// Iterates all graph nodes looking for those matching the configured file
    /// patterns. For each match, reads the [`GeneratedHeaderAnnotation`] to get
    /// source entrypoints, and adds a resolved edge from dist to each entrypoint
    /// node. Nodes without a header annotation or whose entrypoints are not in
    /// the graph are silently skipped.
    fn reduce(&self, ctx: &mut soll_graph::reducer::types::ReducerContext<'_>) {
        if self.config.files.is_empty() {
            return;
        }

        // Collect generated file nodes and their header annotations.
        let generated_nodes: Vec<(soll_core::FileId, Vec<String>)> = ctx
            .graph
            .nodes_by_path()
            .filter(|node| self.config.matches(node.path.as_str()))
            .filter_map(|node| {
                let header: GeneratedHeaderAnnotation = node.annotations.get(&GENERATED_HEADER)?;
                if header.sources.is_empty() {
                    return None;
                }
                Some((node.file_id, header.sources))
            })
            .collect();

        let mut edges: Vec<soll_graph::types::FileEdge> = Vec::new();

        for (dist_file_id, sources) in &generated_nodes {
            for ep in sources {
                let Some(ep_intern_id) = ctx.interner.lookup(ep.as_str()) else {
                    continue;
                };
                let ep_file_id = soll_core::FileId::new(ep_intern_id);

                if ctx.graph.node(ep_file_id).is_none() {
                    continue;
                }

                edges.push(soll_graph::types::FileEdge {
                    from: *dist_file_id,
                    to: ep_file_id,
                    kind: soll_graph::types::EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                    raw_specifier: None,
                });
            }
        }

        for edge in edges {
            ctx.graph.add_edge(edge);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use soll_core::annotations::Annotations;
    use soll_core::path::RootRelativePath;
    use soll_core::vfs::MemoryFs;
    use soll_core::{DiagnosticBag, FileId, Interner, WorkspaceTopology};
    use soll_facts::custom::traits::AstContext;
    use soll_facts::types::FactsMap;
    use soll_graph::reducer::cache::ReducerCache;
    use soll_graph::reducer::traits::GraphReducer;
    use soll_graph::types::{FileNode, ImportGraph};

    use super::super::config::GeneratedConfig;

    /// Helper: adds a file node to the graph and interner.
    fn add_node(graph: &mut ImportGraph, interner: &mut Interner, path: &str) -> FileId {
        let intern_id = interner.intern(path);
        let file_id = FileId::new(intern_id);
        let node = FileNode {
            file_id,
            path: RootRelativePath::new(path),
            annotations: Annotations::new(),
        };
        graph.add_node(node);
        file_id
    }

    /// Helper: adds a file node with a generated_header annotation.
    fn add_node_with_header(
        graph: &mut ImportGraph,
        interner: &mut Interner,
        path: &str,
        header: &GeneratedHeaderAnnotation,
    ) -> FileId {
        let intern_id = interner.intern(path);
        let file_id = FileId::new(intern_id);
        let mut annotations = Annotations::new();
        annotations.set(&GENERATED_HEADER, header);
        let node = FileNode {
            file_id,
            path: RootRelativePath::new(path),
            annotations,
        };
        graph.add_node(node);
        file_id
    }

    #[allow(clippy::disallowed_methods)]
    fn collect_for_test(
        collector: &dyn FactCollector,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        collector.collect(ctx, interner, diagnostics)
    }

    // ── FactCollector tests ─────────────────────────────────────────────────

    #[test]
    fn collector_name() {
        let config = GeneratedConfig { files: vec![] };
        let collector = GeneratedFileCollector::new(config);
        assert_eq!(collector.name(), "GeneratedFile");
    }

    #[test]
    fn collector_extracts_header_from_source() {
        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let collector = GeneratedFileCollector::new(config);

        let source = "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\nconst x = 1;";
        let path = RootRelativePath::new("dist/index.js");
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("dist/index.js"));
        let mut diagnostics = DiagnosticBag::new();

        let ctx = CollectorContext {
            ast: AstContext::None,
            source,
            path: &path,
            file_id,
            imports: &[],
        };

        let output = collect_for_test(&collector, &ctx, &mut interner, &mut diagnostics);

        let header: GeneratedHeaderAnnotation = output.annotations.get(&GENERATED_HEADER).unwrap();
        assert_eq!(header.sources, vec!["src/index.ts"]);
        assert_eq!(header.hash.as_deref(), Some("a1b2c3d4e5f6a7b8"));
    }

    #[test]
    fn collector_handles_file_without_header() {
        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let collector = GeneratedFileCollector::new(config);

        let source = "const x = 1;\n";
        let path = RootRelativePath::new("dist/index.js");
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("dist/index.js"));
        let mut diagnostics = DiagnosticBag::new();

        let ctx = CollectorContext {
            ast: AstContext::None,
            source,
            path: &path,
            file_id,
            imports: &[],
        };

        let output = collect_for_test(&collector, &ctx, &mut interner, &mut diagnostics);

        let header: GeneratedHeaderAnnotation = output.annotations.get(&GENERATED_HEADER).unwrap();
        assert!(header.sources.is_empty());
        assert!(header.hash.is_none());
    }

    #[test]
    fn collector_handles_large_file_header_extraction() {
        let config = GeneratedConfig {
            files: vec!["dist/bundle.js".to_string()],
        };
        let collector = GeneratedFileCollector::new(config);

        // Create a file >100KB with a valid header at the top.
        let header_text = "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash deadbeef12345678\n// @end-soll-generated\n";
        let padding = "x".repeat(200_000); // >100KB
        let content = format!("{header_text}{padding}");

        let path = RootRelativePath::new("dist/bundle.js");
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("dist/bundle.js"));
        let mut diagnostics = DiagnosticBag::new();

        let ctx = CollectorContext {
            ast: AstContext::None,
            source: &content,
            path: &path,
            file_id,
            imports: &[],
        };

        let output = collect_for_test(&collector, &ctx, &mut interner, &mut diagnostics);

        // Even though the content is >100KB, the header should be extracted.
        let ann: GeneratedHeaderAnnotation = output.annotations.get(&GENERATED_HEADER).unwrap();
        assert_eq!(ann.sources, vec!["src/index.ts"]);
        assert_eq!(ann.hash.as_deref(), Some("deadbeef12345678"));
    }

    #[test]
    fn collector_skips_non_matching_path() {
        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let collector = GeneratedFileCollector::new(config);

        let source = "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\n";
        let path = RootRelativePath::new("other/file.js");
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("other/file.js"));
        let mut diagnostics = DiagnosticBag::new();

        let ctx = CollectorContext {
            ast: AstContext::None,
            source,
            path: &path,
            file_id,
            imports: &[],
        };

        let output = collect_for_test(&collector, &ctx, &mut interner, &mut diagnostics);

        // No annotation should be set for a non-matching path.
        let header: Option<GeneratedHeaderAnnotation> = output.annotations.get(&GENERATED_HEADER);
        assert!(header.is_none());
    }

    #[test]
    fn collector_oversized_file_filter_matches_configured_patterns() {
        let config = GeneratedConfig {
            files: vec!["dist/*.js".to_string()],
        };
        let collector = GeneratedFileCollector::new(config);

        let filter = collector.oversized_file_filter().unwrap();
        assert!(filter.matches(&RootRelativePath::new("dist/index.js")));
        assert!(!filter.matches(&RootRelativePath::new("src/index.ts")));
    }

    // ── GraphReducer (edge) tests ───────────────────────────────────────────

    #[test]
    fn edge_reducer_name() {
        let config = GeneratedConfig { files: vec![] };
        let reducer = GeneratedEdgeReducer::new(config);
        assert_eq!(reducer.name(), "GeneratedEdge");
    }

    #[test]
    fn edge_reducer_adds_edges_from_header_sources() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let facts = FactsMap::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        // Add dist node with a header annotation containing source entrypoints.
        let header = GeneratedHeaderAnnotation {
            sources: vec!["src/index.ts".to_string()],
            hash: Some("a1b2c3d4e5f6a7b8".to_string()),
            command: None,
        };
        let dist_id = add_node_with_header(&mut graph, &mut interner, "dist/index.js", &header);
        let src_id = add_node(&mut graph, &mut interner, "src/index.ts");

        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let reducer = GeneratedEdgeReducer::new(config);

        let mut ctx = soll_graph::reducer::types::ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &vfs,
            root: Path::new("/tmp/test-project"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };

        reducer.reduce(&mut ctx);

        // Verify the edge from dist → src was added.
        let edges: Vec<_> = ctx.graph.imports(dist_id).collect();
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].to, src_id);
        assert_eq!(edges[0].kind, soll_graph::types::EdgeKind::Resolved);
    }

    #[test]
    fn edge_reducer_skips_file_without_header() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let facts = FactsMap::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        // Add dist file WITHOUT a header annotation.
        let dist_id = add_node(&mut graph, &mut interner, "dist/index.js");
        let _src_id = add_node(&mut graph, &mut interner, "src/index.ts");

        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let reducer = GeneratedEdgeReducer::new(config);

        let mut ctx = soll_graph::reducer::types::ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &vfs,
            root: Path::new("/tmp/test-project"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };

        // Should not panic — just skip silently.
        reducer.reduce(&mut ctx);

        // No edges should be added.
        let edges: Vec<_> = ctx.graph.imports(dist_id).collect();
        assert!(edges.is_empty());
    }

    #[test]
    fn edge_reducer_skips_undiscovered_entrypoint() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
        let facts = FactsMap::new();
        let topology = WorkspaceTopology::empty();
        let mut diagnostics = DiagnosticBag::new();
        let mut cache = ReducerCache::new();

        // Add dist node with header referencing a source not in the graph.
        let header = GeneratedHeaderAnnotation {
            sources: vec!["src/missing.ts".to_string()],
            hash: Some("a1b2c3d4e5f6a7b8".to_string()),
            command: None,
        };
        let dist_id = add_node_with_header(&mut graph, &mut interner, "dist/index.js", &header);

        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        let reducer = GeneratedEdgeReducer::new(config);

        let mut ctx = soll_graph::reducer::types::ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &vfs,
            root: Path::new("/tmp/test-project"),
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };

        // Should not panic — just skip silently.
        reducer.reduce(&mut ctx);

        let edges: Vec<_> = ctx.graph.imports(dist_id).collect();
        assert!(edges.is_empty());
    }

    #[test]
    fn the_collector_declares_the_generated_annotations_as_cross_file() {
        let collector = GeneratedFileCollector::new(GeneratedConfig {
            files: vec!["dist/*.js".to_owned()],
        });

        assert_eq!(
            collector.writes_cross_file_annotations(),
            [GENERATED_HEADER.name, GENERATED.name]
        );
    }
}
